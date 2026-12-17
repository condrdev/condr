//! What this Client knows of a Device's Teams (ADR 0082): the Teams the Experts page
//! lists, the Team requests in flight, and the Team log of each Workspace whose Team log
//! viewer is open. Teams travel only on request; a Team log only while watched.

use super::*;
use crate::app::outbox::Outbox;
use condr_core::protocol::{Failure, TeamRequest, TeamResponse, WorkspaceQuery, kind};
use condr_core::{Team, TeamLogEntry, TeamLogUpdate, TeamRunStatus, Viewer};
use rust_i18n::t;

/// What a Team request was for, so its answer lands where it belongs.
pub(in crate::app) enum TeamPurpose {
    List,
    /// The Team the Experts page shows, by name.
    Get(String),
    Save,
    /// The Team deleted, by name.
    Delete(String),
    /// Start on the Experts page.
    Start,
}

/// A watched Workspace's current or last Team run.
#[derive(Default)]
pub(in crate::app) struct TeamLogView {
    pub(in crate::app) run: Option<TeamRunStatus>,
    pub(in crate::app) entries: Vec<TeamLogEntry>,
}

#[derive(Default)]
pub(in crate::app) struct DeviceTeams {
    pub(in crate::app) pending: HashMap<u64, TeamPurpose>,
    /// The Device's Teams without prompts, by name, as last listed; `None` until asked.
    pub(in crate::app) listed: Option<Vec<Team>>,
    /// The Device's Server failed a Team Call as `unsupported`: it predates Teams or was
    /// built without them.
    pub(in crate::app) unsupported: bool,
    pub(in crate::app) logs: HashMap<WorkspaceId, TeamLogView>,
    /// The `WatchTeamLog` Call of each Workspace whose Team log this connection watches;
    /// `None` once the Server ended it, so it is not asked again before a Bootstrap.
    pub(in crate::app) watches: HashMap<WorkspaceId, Option<u64>>,
}

impl DeviceTeams {
    /// The stream is gone, and every answer and watch it held with it.
    pub(in crate::app) fn connection_closed(&mut self) {
        self.pending.clear();
        self.logs.clear();
        self.watches.clear();
    }

    /// A Bootstrap arrived: every watch is cancelled, to be opened again, which resends
    /// each log whole (ADR 0082).
    pub(in crate::app) fn bootstrapped(&mut self, outbox: &Outbox) {
        for id in self.watches.drain().filter_map(|(_, id)| id) {
            outbox.send(ClientMessage::Cancel { id });
        }
    }

    /// Sends one Team Call (ADR 0082) and remembers what it was for.
    pub(in crate::app) fn send(
        &mut self,
        outbox: &mut Outbox,
        request: TeamRequest,
        purpose: TeamPurpose,
    ) -> Option<u64> {
        let id = outbox.call(request)?;
        self.pending.insert(id, purpose);
        Some(id)
    }

    /// Takes the answer to the Call `id`. The listed Teams keep their own, and an
    /// `unsupported` says the Server keeps no Teams; any other goes back with what it was
    /// for. An answer nothing waits on is dropped.
    pub(in crate::app) fn receive(
        &mut self,
        id: u64,
        result: Result<TeamResponse, Failure>,
    ) -> Option<(TeamPurpose, Result<TeamResponse, Failure>)> {
        match (self.pending.remove(&id)?, result) {
            (_, Err(failure)) if failure.is(kind::UNSUPPORTED) => {
                self.unsupported = true;
                None
            }
            (TeamPurpose::List, Ok(TeamResponse::ListTeams(teams))) => {
                self.listed = Some(teams);
                None
            }
            answer => Some(answer),
        }
    }

    /// Watches the Team log of each of `workspaces`, the Workspaces with a Team log
    /// viewer, and cancels the watch of any other.
    pub(in crate::app) fn watch(&mut self, outbox: &mut Outbox, workspaces: HashSet<WorkspaceId>) {
        self.watches.retain(|workspace, id| {
            let wanted = workspaces.contains(workspace);
            if let (false, Some(id)) = (wanted, id) {
                outbox.send(ClientMessage::Cancel { id: *id });
            }
            wanted
        });
        self.logs
            .retain(|workspace, _| workspaces.contains(workspace));
        if self.unsupported {
            return;
        }
        for workspace_id in workspaces {
            if self.watches.contains_key(&workspace_id) {
                continue;
            }
            let Some(id) = outbox.call(TeamRequest::WatchTeamLog(WorkspaceQuery { workspace_id }))
            else {
                return;
            };
            self.watches.insert(workspace_id, Some(id));
        }
    }

    /// An update or the end of the watch `id` of `workspace`; whether it is this
    /// connection's current one.
    pub(in crate::app) fn watch_answered(
        &mut self,
        workspace: WorkspaceId,
        id: u64,
        outcome: &Result<TeamLogUpdate, Failure>,
    ) -> bool {
        if self.watches.get(&workspace) != Some(&Some(id)) {
            return false;
        }
        if let Err(failure) = outcome {
            self.unsupported |= failure.is(kind::UNSUPPORTED);
            tracing::debug!(%failure, "a Team log watch ended");
            self.watches.insert(workspace, None);
        }
        true
    }

    pub(in crate::app) fn apply_log(&mut self, update: TeamLogUpdate) {
        let log = self.logs.entry(update.workspace).or_default();
        if update.reset {
            *log = TeamLogView {
                run: update.run,
                entries: update.entries,
            };
            return;
        }
        if let Some(run) = update.run {
            log.run = Some(run);
        }
        for entry in update.entries {
            match log.entries.iter_mut().find(|known| known.id == entry.id) {
                Some(known) => *known = entry,
                None => log.entries.push(entry),
            }
        }
    }
}

/// The Workspaces of `session` that have a Team log viewer.
fn team_log_workspaces(session: Option<&Session>) -> HashSet<WorkspaceId> {
    let Some(session) = session else {
        return HashSet::new();
    };
    session
        .workspaces()
        .iter()
        .filter(|workspace| {
            workspace
                .tabs()
                .iter()
                .flat_map(|tab| tab.panes())
                .any(|pane| pane.viewer() == Some(&Viewer::TeamLog))
        })
        .map(|workspace| workspace.id())
        .collect()
}

impl ServerConnection {
    /// Watches the Team log of every Workspace with a Team log viewer, when that set
    /// changed or the connection is new.
    pub(super) fn sync_team_log_watch(&mut self) {
        if self.status != ConnectionStatus::Connected {
            return;
        }
        let workspaces = team_log_workspaces(self.presented_session());
        self.device_teams.watch(&mut self.outbox, workspaces);
    }
}

impl Condr {
    /// A `WatchTeamLog` Reply: an update to the Workspace's log, or the watch's end.
    pub(in crate::app) fn team_log_answered(
        &mut self,
        key: ConnectionKey,
        id: u64,
        workspace: WorkspaceId,
        outcome: Result<TeamLogUpdate, Failure>,
    ) -> bool {
        let Some(connection) = self.connection_mut(key) else {
            return false;
        };
        if !connection
            .device_teams
            .watch_answered(workspace, id, &outcome)
        {
            return false;
        }
        if let Ok(update) = outcome {
            self.team_log_updated(key, update);
        }
        true
    }

    /// A watched Team log changed: it follows new messages when it was at the bottom.
    pub(in crate::app) fn team_log_updated(&mut self, key: ConnectionKey, update: TeamLogUpdate) {
        let scroll = self
            .team_log
            .scroll
            .entry((key, update.workspace))
            .or_default();
        let at_bottom = -scroll.offset().y >= scroll.max_offset().y - px(4.);
        if at_bottom || update.reset {
            scroll.scroll_to_bottom();
        }
        if let Some(connection) = self.connection_mut(key) {
            connection.device_teams.apply_log(update);
        }
    }

    /// A Team Call's answer.
    pub(in crate::app) fn team_answered(
        &mut self,
        key: ConnectionKey,
        id: u64,
        result: Result<TeamResponse, Failure>,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let Some(answer) = connection.device_teams.receive(id, result) else {
            return;
        };
        match answer {
            (TeamPurpose::Get(name), Ok(TeamResponse::GetTeam(team))) => {
                self.team_fetched(key, &name, team, cx);
            }
            (TeamPurpose::Save, Ok(TeamResponse::SetTeam(team))) => {
                self.team_saved(key, team, cx);
            }
            (TeamPurpose::Delete(name), Ok(_)) => {
                self.team_deleted(key, &name, cx);
            }
            (TeamPurpose::Save, Err(error)) => {
                self.team_form_refused(key, error, cx);
            }
            (TeamPurpose::Get(name), Err(error)) => {
                self.team_missing(key, &name, error, cx);
            }
            (TeamPurpose::Start, result) => {
                self.team_started(key, result, cx);
            }
            (_, Err(error)) => {
                self.report_error(t!("experts.request_failed", error = error.message), cx);
            }
            (_, Ok(_)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the app module's glob brings in GPUI's `#[test]` macro.
    use super::{DeviceTeams, TeamPurpose};
    use crate::app::outbox::Outbox;
    use condr_core::protocol::{
        Call, ClientMessage, Failure, Request, TeamRequest, TeamResponse, kind,
    };
    use condr_core::{Team, TeamLogEntry, TeamLogEvent, TeamLogUpdate, WorkspaceId};
    use std::collections::{HashMap, HashSet};

    fn team(name: &str) -> Team {
        Team {
            id: None,
            name: name.into(),
            description: String::new(),
            max_members: 2,
            roles: Vec::new(),
        }
    }

    fn entry(id: u64, member: &str) -> TeamLogEntry {
        TeamLogEntry {
            id,
            at: id,
            event: TeamLogEvent::Left {
                member: member.into(),
            },
        }
    }

    fn workspaces(ids: &[u64]) -> HashSet<WorkspaceId> {
        ids.iter().copied().map(WorkspaceId::from_u64).collect()
    }

    #[test]
    fn a_list_keeps_its_teams_and_other_answers_go_back_with_their_request() {
        let (mut outbox, _sent) = Outbox::connected();
        let mut teams = DeviceTeams::default();
        let list = teams
            .send(&mut outbox, TeamRequest::ListTeams(()), TeamPurpose::List)
            .unwrap();
        let get = teams
            .send(
                &mut outbox,
                TeamRequest::GetTeam("Review".into()),
                TeamPurpose::Get("Review".into()),
            )
            .unwrap();
        assert!(
            teams
                .receive(list, Ok(TeamResponse::ListTeams(vec![team("Review")])))
                .is_none()
        );
        assert_eq!(teams.listed.as_ref().map(Vec::len), Some(1));
        assert!(matches!(
            teams.receive(get, Ok(TeamResponse::GetTeam(team("Review")))),
            Some((TeamPurpose::Get(name), Ok(_))) if name == "Review"
        ));
        assert!(
            teams
                .receive(get, Ok(TeamResponse::DeleteTeam(())))
                .is_none()
        );

        // A Server that predates Teams refuses the next one.
        let list = teams
            .send(&mut outbox, TeamRequest::ListTeams(()), TeamPurpose::List)
            .unwrap();
        assert!(teams.receive(list, Err(Failure::unsupported())).is_none());
        assert!(teams.unsupported);
        assert!(teams.pending.is_empty(), "nothing in flight to refuse");
    }

    /// The `WatchTeamLog` Calls among `sent`, by Workspace.
    fn watches_opened(
        sent: &std::sync::mpsc::Receiver<ClientMessage>,
    ) -> HashMap<WorkspaceId, u64> {
        sent.try_iter()
            .map(|message| match message {
                ClientMessage::Call(Call {
                    id,
                    request: Request::Team(TeamRequest::WatchTeamLog(query)),
                    ..
                }) => (query.workspace_id, id),
                other => panic!("only watches open: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn each_viewed_workspace_has_one_watch_that_ends_with_its_viewer_or_a_bootstrap() {
        let (mut outbox, sent) = Outbox::connected();
        let mut teams = DeviceTeams::default();
        teams.watch(&mut outbox, workspaces(&[]));
        assert!(sent.try_recv().is_err(), "nothing to watch, nothing said");

        teams.watch(&mut outbox, workspaces(&[1, 2]));
        let opened = watches_opened(&sent);
        assert_eq!(opened.len(), 2);
        teams.watch(&mut outbox, workspaces(&[1, 2]));
        assert!(
            sent.try_recv().is_err(),
            "a watched Workspace is not asked again"
        );

        for workspace in [1, 2] {
            teams.apply_log(TeamLogUpdate {
                workspace: WorkspaceId::from_u64(workspace),
                run: None,
                entries: vec![entry(1, "a")],
                reset: true,
            });
        }
        teams.watch(&mut outbox, workspaces(&[1]));
        let two = opened[&WorkspaceId::from_u64(2)];
        assert!(matches!(sent.try_recv(), Ok(ClientMessage::Cancel { id }) if id == two));
        assert_eq!(teams.logs.len(), 1, "a log no viewer shows is dropped");
        assert!(
            !teams.watch_answered(WorkspaceId::from_u64(2), two, &Err(Failure::internal())),
            "the cancelled watch's Replies are no one's"
        );

        // One the Server ended is not asked again before a Bootstrap.
        let one = WorkspaceId::from_u64(1);
        let ended = Err(Failure::new(kind::WORKSPACE_NOT_FOUND, "closed"));
        assert!(teams.watch_answered(one, opened[&one], &ended));
        teams.watch(&mut outbox, workspaces(&[1]));
        assert!(sent.try_recv().is_err());
        teams.bootstrapped(&outbox);
        assert!(
            sent.try_recv().is_err(),
            "an ended watch has nothing to cancel"
        );

        // A Bootstrap cancels every open watch, which the sync then opens again.
        teams.watch(&mut outbox, workspaces(&[1]));
        let reopened = watches_opened(&sent)[&one];
        teams.bootstrapped(&outbox);
        assert!(matches!(sent.try_recv(), Ok(ClientMessage::Cancel { id }) if id == reopened));
        teams.watch(&mut outbox, workspaces(&[1]));
        assert_eq!(watches_opened(&sent).len(), 1);

        // Gone with the connection: nothing to cancel, and the next one asks again.
        teams.connection_closed();
        assert!(teams.logs.is_empty() && teams.watches.is_empty());

        // Not connected: nothing goes, so it is asked once it can be.
        let mut offline = DeviceTeams::default();
        offline.watch(&mut Outbox::default(), workspaces(&[1]));
        assert!(offline.watches.is_empty());
    }

    #[test]
    fn a_log_update_replaces_on_reset_and_otherwise_merges_by_entry() {
        let mut teams = DeviceTeams::default();
        let update = |entries, reset| TeamLogUpdate {
            workspace: WorkspaceId::from_u64(1),
            run: None,
            entries,
            reset,
        };
        teams.apply_log(update(vec![entry(1, "a"), entry(2, "b")], true));
        teams.apply_log(update(vec![entry(2, "c"), entry(3, "d")], false));
        let log = &teams.logs[&WorkspaceId::from_u64(1)].entries;
        assert_eq!(log.iter().map(|e| e.id).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(log[1], entry(2, "c"));
        teams.apply_log(update(vec![entry(9, "z")], true));
        assert_eq!(
            teams.logs[&WorkspaceId::from_u64(1)].entries,
            [entry(9, "z")]
        );
    }
}
