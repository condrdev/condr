//! What this Client knows of a Device's Teams (ADR 0082): the Teams the Experts page
//! lists, the Team requests in flight, and the Team log of each Workspace whose Team log
//! viewer is open. Teams travel only on request; a Team log only while watched.

use super::*;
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

    fn apply_log(&mut self, update: TeamLogUpdate) {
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

impl ServerConnection {
    /// Sends one Team request (ADR 0082) and remembers what it was for.
    pub(super) fn send_team(&mut self, command: TeamCommand, request: TeamRequest) -> Option<u64> {
        let request_id = self
            .outbox
            .request(|server_id, _, request_id| ClientMessage::Team {
                server_id,
                request_id,
                command,
            })?;
        self.device_teams.pending.insert(request_id, request);
        Some(request_id)
    }

    /// The Workspaces of this Device that have a Team log viewer.
    fn team_log_workspaces(&self) -> HashSet<WorkspaceId> {
        let Some(session) = self.presented_session() else {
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

    /// Watches the Team log of every Workspace with a Team log viewer, when that set
    /// changed or the connection is new.
    pub(super) fn sync_team_log_watch(&mut self) {
        if self.device_teams.unsupported || self.status != ConnectionStatus::Connected {
            return;
        }
        let workspaces = self.team_log_workspaces();
        if self.device_teams.watched.as_ref() == Some(&workspaces) {
            return;
        }
        // Nothing to watch on a connection that never watched: a Server that predates
        // Teams never sees the message.
        if workspaces.is_empty() && self.device_teams.watched.is_none() {
            self.device_teams.watched = Some(workspaces);
            return;
        }
        if self.outbox.send(ClientMessage::WatchTeamLog {
            workspaces: workspaces.iter().copied().collect(),
        }) {
            self.device_teams
                .logs
                .retain(|workspace, _| workspaces.contains(workspace));
            self.device_teams.watched = Some(workspaces);
        }
    }
}

impl Condr {
    /// A watched Team log changed: it follows new messages when it was at the bottom.
    pub(in crate::app) fn team_log_updated(&mut self, key: ConnectionKey, update: TeamLogUpdate) {
        let scroll = self
            .team_log_scroll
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
        let Some(request) = connection.device_teams.pending.remove(&request_id) else {
            return;
        };
        match (request, result) {
            (TeamRequest::List, Ok(TeamResponse::Teams(teams))) => {
                connection.device_teams.listed = Some(teams);
            }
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
