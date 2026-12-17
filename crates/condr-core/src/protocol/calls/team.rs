//! `TeamService`'s requests and responses (ADR 0082): the Device's Teams and their runs. A
//! request that names only its Team is the Team's name, and `ListTeams` names nothing.

use crate::{MemberStatus, PaneId, RunAction, RunTarget, TabId, TeamLogEntry, TeamRunId};
use crate::{TeamRunStatus, WorkspaceId};

/// Starts a run of the Team named `team`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TeamStart {
    pub team: String,
    /// `None`: the caller's Workspace.
    pub workspace: Option<WorkspaceId>,
    pub message: Option<String>,
    /// The Pane the request comes from, which becomes the requester; `None`: the user,
    /// from outside any Pane.
    pub caller: Option<PaneId>,
}

/// One action on the Team run `target` means.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TeamRunRequest {
    pub target: RunTarget,
    pub caller: Option<PaneId>,
    pub action: RunAction,
}

/// The Leader a Start started, or the Member an AddMember brought in.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TeamMemberStarted {
    pub run: TeamRunId,
    pub tab: TabId,
    pub member: MemberStatus,
    pub warnings: Vec<String>,
}

/// Who a message reached.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TeamSent {
    pub run: TeamRunId,
    pub recipients: Vec<String>,
}

/// Every entry of a run's Team log.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TeamLog {
    pub run: TeamRunId,
    pub entries: Vec<TeamLogEntry>,
}

/// What `ActOnTeamRun` answers, by its action.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TeamRunResponse {
    /// `Status`'s and `Stop`'s.
    Run(TeamRunStatus),
    /// `AddMember`'s.
    Member(TeamMemberStarted),
    /// `Send`'s.
    Sent(TeamSent),
    /// `Log`'s.
    Log(TeamLog),
    /// `RemoveMember`'s.
    Done,
}
