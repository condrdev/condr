//! Teams (ADR 0082): a named set of Roles kept on a Device's Server, one of them the
//! Leader, and the Team runs that put one to work in a Workspace. The Leader Agent brings
//! in Members by Role; the Server carries messages between them and keeps the Team log.

use crate::{AgentKind, AgentState, PaneId, TabId, TaskId, WorkspaceId};
use std::path::PathBuf;

/// At most this many Roles in a Team.
pub const MAX_TEAM_ROLES: usize = 8;
/// The highest `max_members` a Team takes, and the one a new Team has.
pub const MAX_TEAM_MEMBERS: u32 = 16;
pub const DEFAULT_TEAM_MEMBERS: u32 = 8;
/// A Team's name, in bytes.
pub const MAX_TEAM_NAME_BYTES: usize = 200;
/// A Team's or a Role's description, in bytes.
pub const MAX_TEAM_DESCRIPTION_BYTES: usize = 4 * 1024;
/// A Role's name, in bytes.
pub const MAX_ROLE_NAME_BYTES: usize = 32;
/// A Role's prompt, in bytes.
pub const MAX_ROLE_PROMPT_BYTES: usize = 64 * 1024;
/// A message, in bytes, as `agent prompt` takes one.
pub const MAX_TEAM_MESSAGE_BYTES: usize = 1024 * 1024;

/// What a failed Team request answers with, as `.error.code` (ADR 0082).
pub mod team_error {
    pub const TEAM_NOT_FOUND: &str = "team_not_found";
    /// A field breaks its rule; the message names it.
    pub const INVALID_TEAM: &str = "invalid_team";
    pub const NAME_TAKEN: &str = "name_taken";
    pub const WORKSPACE_NOT_FOUND: &str = "workspace_not_found";
    /// The command names no run and the caller's Workspace has none.
    pub const NO_TEAM_RUN: &str = "no_team_run";
    pub const TEAM_RUN_ENDED: &str = "team_run_ended";
    /// The Workspace already has a Team run going, or one starting.
    pub const TEAM_RUN_GOING: &str = "team_run_going";
    /// Only the Leader, or someone who is no Member, may do this.
    pub const NOT_ALLOWED: &str = "not_allowed";
    pub const ROLE_NOT_FOUND: &str = "role_not_found";
    pub const MEMBER_NOT_FOUND: &str = "member_not_found";
    /// `max_members` Members are running already.
    pub const TEAM_FULL: &str = "team_full";
    pub const AGENT_UNAVAILABLE: &str = "agent_unavailable";
    pub const INVALID_MESSAGE: &str = "invalid_message";
    pub const SHELL_NOT_READY: &str = "shell_not_ready";
    pub const AGENT_START_FAILED: &str = "agent_start_failed";
    pub const BRIEF_FAILED: &str = "brief_failed";
    pub const UNSUPPORTED_PATH: &str = "unsupported_path";
    pub const SERVER_STOPPING: &str = "server_stopping";
    pub const INTERNAL_ERROR: &str = "internal_error";
}

macro_rules! uuid_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(uuid::Uuid);

        impl $name {
            pub const fn from_bytes(bytes: [u8; 16]) -> Self {
                Self(uuid::Uuid::from_bytes(bytes))
            }

            pub const fn as_bytes(&self) -> &[u8; 16] {
                self.0.as_bytes()
            }

            pub const fn from_uuid(id: uuid::Uuid) -> Self {
                Self(id)
            }

            /// The id whose 128 bits are `value`, for tests and fixtures.
            pub const fn from_u128(value: u128) -> Self {
                Self(uuid::Uuid::from_u128(value))
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.hyphenated().fmt(formatter)
            }
        }

        impl std::str::FromStr for $name {
            type Err = uuid::Error;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                text.parse().map(Self)
            }
        }
    };
}

uuid_id!(
    /// A Team's id, a UUIDv7 its Server gives it.
    TeamId
);
uuid_id!(
    /// A Team run's id, a UUIDv7 its Server gives it.
    TeamRunId
);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Team {
    /// `None` only in a `Set` that creates it.
    pub id: Option<TeamId>,
    pub name: String,
    pub description: String,
    /// How many Members a run may have at once, the Leader included.
    pub max_members: u32,
    pub roles: Vec<Role>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Role {
    pub name: String,
    pub agent: AgentKind,
    /// When to bring one in; the Leader reads it.
    pub description: String,
    /// What its Members read; empty in a list.
    pub prompt: String,
    pub leader: bool,
}

impl Team {
    pub fn leader(&self) -> Option<&Role> {
        self.roles.iter().find(|role| role.leader)
    }

    pub fn role(&self, name: &str) -> Option<&Role> {
        self.roles.iter().find(|role| role.name == name)
    }

    /// The Team without its Roles' prompts, as a list carries it.
    pub fn summary(&self) -> Self {
        let mut team = self.clone();
        for role in &mut team.roles {
            role.prompt.clear();
        }
        team
    }

    /// Every rule ADR 0082 gives its fields, the first one broken naming its field.
    pub fn validate(&self) -> Result<(), TeamError> {
        let invalid = |message: String| Err(TeamError::new(team_error::INVALID_TEAM, message));
        if self.name.trim().is_empty() || self.name.len() > MAX_TEAM_NAME_BYTES {
            return invalid(format!(
                "name: required, at most {MAX_TEAM_NAME_BYTES} bytes"
            ));
        }
        if self.description.len() > MAX_TEAM_DESCRIPTION_BYTES {
            return invalid(format!(
                "description: at most {MAX_TEAM_DESCRIPTION_BYTES} bytes"
            ));
        }
        if !(1..=MAX_TEAM_MEMBERS).contains(&self.max_members) {
            return invalid(format!("max_members: 1 to {MAX_TEAM_MEMBERS}"));
        }
        if self.roles.is_empty() || self.roles.len() > MAX_TEAM_ROLES {
            return invalid(format!("roles: 1 to {MAX_TEAM_ROLES}"));
        }
        if self.roles.iter().filter(|role| role.leader).count() != 1 {
            return invalid("roles: exactly one is the Leader".into());
        }
        for (index, role) in self.roles.iter().enumerate() {
            if !valid_role_name(&role.name) {
                return invalid(format!(
                    "roles[{index}].name: a lowercase letter, then lowercase letters, digits \
                     and -, at most {MAX_ROLE_NAME_BYTES} bytes, not ending in - and digits, \
                     neither leader nor requester"
                ));
            }
            if self.roles[..index]
                .iter()
                .any(|other| other.name == role.name)
            {
                return invalid(format!("roles[{index}].name: {} is taken", role.name));
            }
            if !can_join_team(role.agent) {
                return invalid(format!(
                    "roles[{index}].agent: {} is not fully supported",
                    role.agent.label()
                ));
            }
            if role.description.len() > MAX_TEAM_DESCRIPTION_BYTES {
                return invalid(format!(
                    "roles[{index}].description: at most {MAX_TEAM_DESCRIPTION_BYTES} bytes"
                ));
            }
            if role.prompt.len() > MAX_ROLE_PROMPT_BYTES {
                return invalid(format!(
                    "roles[{index}].prompt: at most {MAX_ROLE_PROMPT_BYTES} bytes"
                ));
            }
        }
        Ok(())
    }
}

/// A Role's name builds its Members' names, `<role>-<n>`, so it cannot end like one, nor be
/// `leader`, `requester` or `user`, which messages name.
pub fn valid_role_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    let ends_numbered = name.rsplit_once('-').is_some_and(|(_, tail)| {
        !tail.is_empty() && tail.bytes().all(|byte| byte.is_ascii_digit())
    });
    (1..=MAX_ROLE_NAME_BYTES).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
        && !name.ends_with('-')
        && !ends_numbered
        && !matches!(name, "leader" | "requester" | "user")
}

/// An Agent a Role can name: one that reports its state, so messages reach it, and takes an
/// initial prompt, so its Brief does.
pub fn can_join_team(agent: AgentKind) -> bool {
    let spec = agent.spec();
    spec.hooks().is_some() && spec.initial_prompt.args("").is_some()
}

/// Which Team run a command means: the one named, else `Workspace`'s, else the caller's.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunTarget {
    Run(TeamRunId),
    Workspace(WorkspaceId),
    /// The run the caller is a Member of, else its Workspace's.
    Caller,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TeamCommand {
    /// Every Team, without prompts.
    List,
    Get {
        team: String,
    },
    Set {
        team: Team,
    },
    Delete {
        team: String,
    },
    Start {
        team: String,
        /// `None`: the caller's Workspace.
        workspace: Option<WorkspaceId>,
        message: Option<String>,
        caller: Option<PaneId>,
    },
    Run {
        target: RunTarget,
        caller: Option<PaneId>,
        action: RunAction,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RunAction {
    Status,
    AddMember {
        role: String,
        message: Option<String>,
    },
    RemoveMember {
        member: String,
    },
    Send {
        to: String,
        message: String,
    },
    Log,
    Stop {
        close_members: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TeamResponse {
    Teams(Vec<Team>),
    Team(Team),
    Done,
    Run(TeamRunStatus),
    /// The Leader a `Start` started, or the Member an `AddMember` brought in.
    Member {
        run: TeamRunId,
        tab: TabId,
        member: MemberStatus,
        warnings: Vec<String>,
    },
    Sent {
        run: TeamRunId,
        recipients: Vec<String>,
    },
    Log {
        run: TeamRunId,
        entries: Vec<TeamLogEntry>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TeamError {
    /// One of [`team_error`].
    pub code: String,
    pub message: String,
}

impl TeamError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TeamRunStatus {
    pub id: TeamRunId,
    /// The Team's name when the run started.
    pub team: String,
    pub workspace: WorkspaceId,
    pub task: Option<TaskId>,
    pub requester: Option<PaneId>,
    pub members: Vec<MemberStatus>,
    pub ended: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberStatus {
    pub name: String,
    pub role: String,
    pub agent: AgentKind,
    pub pane: PaneId,
    pub leader: bool,
    /// Of the Agent in its Pane, `Unknown` without one.
    pub state: AgentState,
    /// Messages waiting for it.
    pub queued: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TeamLogEntry {
    pub id: u64,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    pub event: TeamLogEvent,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TeamLogEvent {
    Started {
        team: String,
    },
    Joined {
        member: String,
        role: String,
        pane: PaneId,
    },
    Left {
        member: String,
    },
    Message(TeamMessage),
    Ended,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TeamMessage {
    /// A Member's name, `requester`, `pane-<id>`, or `user` from outside any Pane.
    pub from: String,
    /// As the sender wrote it.
    pub to: String,
    /// The whole text, or its first 4 KiB when `file` holds it.
    pub text: String,
    pub file: Option<PathBuf>,
    pub deliveries: Vec<Delivery>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Delivery {
    pub recipient: String,
    pub state: DeliveryState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryState {
    Waiting,
    Delivered { at: u64 },
    Undelivered,
}

/// What a connection watching a Workspace's Team log receives (ADR 0082): its current or
/// last run's status when that changed, and the entries added or changed. `reset` replaces
/// all a Client had for the Workspace; a Workspace without a run resets to nothing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TeamLogUpdate {
    pub workspace: WorkspaceId,
    pub run: Option<TeamRunStatus>,
    pub entries: Vec<TeamLogEntry>,
    pub reset: bool,
}

/// What a Server keeps of a Team run (ADR 0082), in `server.sqlite`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TeamRunRecord {
    pub id: TeamRunId,
    /// The Team as it was when the run started.
    pub team: Team,
    pub workspace: WorkspaceId,
    pub task: Option<TaskId>,
    pub requester: Option<PaneId>,
    pub members: Vec<MemberRecord>,
    pub log: Vec<TeamLogEntry>,
    pub ended: bool,
    /// The last number each Role's Members took, never reused within the run.
    pub numbers: std::collections::BTreeMap<String, u32>,
    /// The log entries of the messages waiting for the requester.
    pub requester_queue: Vec<u64>,
    /// The run's Tabs, in the order they opened.
    pub tabs: Vec<TabId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemberRecord {
    pub name: String,
    pub role: String,
    pub pane: PaneId,
    /// The log entries of the messages waiting for it.
    pub queue: Vec<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_role_name_cannot_pass_for_a_member_or_a_name_every_run_has() {
        for good in ["dev", "code-review", "qa2", "a"] {
            assert!(valid_role_name(good), "{good}");
        }
        for bad in [
            "",
            "Dev",
            "2dev",
            "dev-",
            "dev-2",
            "dev_x",
            "leader",
            "requester",
            "user",
            "dév",
            &"a".repeat(33),
        ] {
            assert!(!valid_role_name(bad), "{bad}");
        }
    }

    #[test]
    fn a_team_needs_exactly_one_leader_and_distinct_roles() {
        let role = |name: &str, leader| Role {
            name: name.into(),
            agent: AgentKind::Claude,
            description: String::new(),
            prompt: String::new(),
            leader,
        };
        let team = |roles| Team {
            id: None,
            name: "full stack".into(),
            description: String::new(),
            max_members: DEFAULT_TEAM_MEMBERS,
            roles,
        };
        assert!(
            team(vec![role("lead", true), role("dev", false)])
                .validate()
                .is_ok()
        );
        for roles in [
            vec![role("dev", false)],
            vec![role("lead", true), role("dev", true)],
            vec![role("lead", true), role("lead", false)],
        ] {
            assert_eq!(
                team(roles).validate().unwrap_err().code,
                team_error::INVALID_TEAM
            );
        }
        let mut crowded = team(vec![role("lead", true)]);
        crowded.max_members = MAX_TEAM_MEMBERS + 1;
        assert!(crowded.validate().is_err());
    }
}
