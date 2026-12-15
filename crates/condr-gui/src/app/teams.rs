//! What this Client knows of a Device's Teams (ADR 0082): the Teams the Experts page
//! lists, the Team requests in flight, and the Team log of each Workspace whose Team log
//! viewer is open. Teams travel only on request; a Team log only while watched.

use super::*;
use crate::app::outbox::Outbox;
use condr_core::{
    Team, TeamCommand, TeamError, TeamLogEntry, TeamLogUpdate, TeamResponse, TeamRunStatus, Viewer,
};
use rust_i18n::t;

/// What a Team request was for, so its answer lands where it belongs.
pub(in crate::app) enum TeamRequest {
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
    pub(in crate::app) pending: HashMap<u64, TeamRequest>,
    /// The Device's Teams without prompts, by name, as last listed; `None` until asked.
    pub(in crate::app) listed: Option<Vec<Team>>,
    /// The Device's Server refused a Team request as one that predates Teams.
    pub(in crate::app) unsupported: bool,
    pub(in crate::app) logs: HashMap<WorkspaceId, TeamLogView>,
    /// The Workspaces this connection last asked the Team logs of; `None` once the
    /// connection is new, so the next sync asks again.
    pub(in crate::app) watched: Option<HashSet<WorkspaceId>>,
}

impl DeviceTeams {
    /// The stream is gone, and every answer and watch it held with it.
    pub(in crate::app) fn connection_closed(&mut self) {
        self.pending.clear();
        self.logs.clear();
        self.watched = None;
    }

    /// An `UNSUPPORTED_REQUEST` answers the Team request in flight, when there is one:
    /// the Server predates Teams.
    pub(in crate::app) fn refused(&mut self) -> bool {
        if self.pending.is_empty() {
            return false;
        }
        self.pending.clear();
        self.unsupported = true;
        true
    }

    /// Sends one Team request (ADR 0082) and remembers what it was for.
    pub(in crate::app) fn send(
        &mut self,
        outbox: &mut Outbox,
        command: TeamCommand,
        request: TeamRequest,
    ) -> Option<u64> {
        let request_id = outbox.request(|server_id, _, request_id| ClientMessage::Team {
            server_id,
            request_id,
            command,
        })?;
        self.pending.insert(request_id, request);
        Some(request_id)
    }

    /// Takes the answer to `request_id`. The listed Teams keep their own; any other goes
    /// back with what it was for. An answer nothing waits on is dropped.
    pub(in crate::app) fn receive(
        &mut self,
        request_id: u64,
        result: Result<TeamResponse, TeamError>,
    ) -> Option<(TeamRequest, Result<TeamResponse, TeamError>)> {
        match (self.pending.remove(&request_id)?, result) {
            (TeamRequest::List, Ok(TeamResponse::Teams(teams))) => {
                self.listed = Some(teams);
                None
            }
            answer => Some(answer),
        }
    }

    /// Watches the Team logs of `workspaces`, the Workspaces with a Team log viewer,
    /// when that set changed or the connection is new.
    pub(in crate::app) fn watch(&mut self, outbox: &Outbox, workspaces: HashSet<WorkspaceId>) {
        if self.unsupported || self.watched.as_ref() == Some(&workspaces) {
            return;
        }
        // Nothing to watch on a connection that never watched: a Server that predates
        // Teams never sees the message.
        if workspaces.is_empty() && self.watched.is_none() {
            self.watched = Some(workspaces);
            return;
        }
        if outbox.send(ClientMessage::WatchTeamLog {
            workspaces: workspaces.iter().copied().collect(),
        }) {
            self.logs
                .retain(|workspace, _| workspaces.contains(workspace));
            self.watched = Some(workspaces);
        }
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
        self.device_teams.watch(&self.outbox, workspaces);
    }
}

impl Condr {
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

    pub(in crate::app) fn team_answered(
        &mut self,
        key: ConnectionKey,
        request_id: u64,
        result: Result<TeamResponse, TeamError>,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let Some(answer) = connection.device_teams.receive(request_id, result) else {
            return;
        };
        match answer {
            (TeamRequest::Get(name), Ok(TeamResponse::Team(team))) => {
                self.team_fetched(key, &name, team, cx);
            }
            (TeamRequest::Save, Ok(TeamResponse::Team(team))) => {
                self.team_saved(key, team, cx);
            }
            (TeamRequest::Delete(name), Ok(_)) => {
                self.team_deleted(key, &name, cx);
            }
            (TeamRequest::Save, Err(error)) => {
                self.team_form_refused(key, error, cx);
            }
            (TeamRequest::Get(name), Err(error)) => {
                self.team_missing(key, &name, error, cx);
            }
            (TeamRequest::Start, result) => {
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
    use super::{DeviceTeams, TeamRequest};
    use crate::app::outbox::Outbox;
    use condr_core::protocol::ClientMessage;
    use condr_core::{
        Team, TeamCommand, TeamLogEntry, TeamLogEvent, TeamLogUpdate, TeamResponse, WorkspaceId,
    };
    use std::collections::HashSet;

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
            .send(&mut outbox, TeamCommand::List, TeamRequest::List)
            .unwrap();
        let get = teams
            .send(
                &mut outbox,
                TeamCommand::Get {
                    team: "Review".into(),
                },
                TeamRequest::Get("Review".into()),
            )
            .unwrap();
        assert!(
            teams
                .receive(list, Ok(TeamResponse::Teams(vec![team("Review")])))
                .is_none()
        );
        assert_eq!(teams.listed.as_ref().map(Vec::len), Some(1));
        assert!(matches!(
            teams.receive(get, Ok(TeamResponse::Team(team("Review")))),
            Some((TeamRequest::Get(name), Ok(_))) if name == "Review"
        ));
        assert!(teams.receive(get, Ok(TeamResponse::Done)).is_none());

        // A Server that predates Teams refuses the next one.
        teams.send(&mut outbox, TeamCommand::List, TeamRequest::List);
        assert!(teams.refused());
        assert!(teams.unsupported);
        assert!(!teams.refused(), "nothing in flight to refuse");
    }

    #[test]
    fn the_watch_follows_the_viewers_and_says_nothing_to_a_connection_that_never_watched() {
        let (outbox, sent) = Outbox::connected();
        let mut teams = DeviceTeams::default();
        teams.watch(&outbox, workspaces(&[]));
        assert!(sent.try_recv().is_err(), "nothing to watch, nothing said");

        teams.watch(&outbox, workspaces(&[1, 2]));
        assert!(
            matches!(sent.try_recv(), Ok(ClientMessage::WatchTeamLog { workspaces }) if workspaces.len() == 2)
        );
        teams.watch(&outbox, workspaces(&[1, 2]));
        assert!(sent.try_recv().is_err(), "the same set is not asked again");

        for workspace in [1, 2] {
            teams.apply_log(TeamLogUpdate {
                workspace: WorkspaceId::from_u64(workspace),
                run: None,
                entries: vec![entry(1, "a")],
                reset: true,
            });
        }
        teams.watch(&outbox, workspaces(&[1]));
        assert!(sent.try_recv().is_ok());
        assert_eq!(teams.logs.len(), 1, "a log no viewer shows is dropped");

        // Gone with the connection: the next one asks again.
        teams.connection_closed();
        assert!(teams.logs.is_empty() && teams.watched.is_none());
        teams.watch(&outbox, workspaces(&[1]));
        assert!(sent.try_recv().is_ok());

        // Not connected: nothing goes, so the set is asked for once it can be.
        let mut offline = DeviceTeams::default();
        offline.watch(&Outbox::default(), workspaces(&[1]));
        assert!(offline.watched.is_none());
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
