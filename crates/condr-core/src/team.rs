//! Teams (ADR 0082): a named set of Roles kept on a Device's Server, one of them the
//! Leader, which works in a group chat (ADR 0120).

use crate::AgentKind;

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
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Team {
    /// `None` only in a `Set` that creates it.
    pub id: Option<TeamId>,
    pub name: String,
    pub description: String,
    /// How many Members a group chat may have at once, the Leader included.
    pub max_members: u32,
    pub roles: Vec<Role>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Role {
    pub name: String,
    pub agent: AgentKind,
    /// What to ask it for; the other Members read it.
    pub description: String,
    /// What its Members read; empty in a list.
    pub prompt: String,
    pub leader: bool,
    pub settings: RoleSettings,
}

/// What its Members' Chats start with; `None` leaves the CLI's own (ADR 0120).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RoleSettings {
    pub mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
    pub ultracode: Option<bool>,
}

impl Team {
    pub fn leader(&self) -> Option<&Role> {
        self.roles.iter().find(|role| role.leader)
    }

    pub fn role(&self, name: &str) -> Option<&Role> {
        self.roles.iter().find(|role| role.name == name)
    }

    /// How many Members may be in its group chat at once: one for each Role at least, whatever
    /// a Team kept before ADR 0120 says.
    pub fn places(&self) -> usize {
        (self.max_members as usize).max(self.roles.len())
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
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.name.len() > MAX_TEAM_NAME_BYTES {
            return Err(format!(
                "name: required, at most {MAX_TEAM_NAME_BYTES} bytes"
            ));
        }
        if self.description.len() > MAX_TEAM_DESCRIPTION_BYTES {
            return Err(format!(
                "description: at most {MAX_TEAM_DESCRIPTION_BYTES} bytes"
            ));
        }
        if !(1..=MAX_TEAM_MEMBERS).contains(&self.max_members) {
            return Err(format!("max_members: 1 to {MAX_TEAM_MEMBERS}"));
        }
        if self.roles.is_empty() || self.roles.len() > MAX_TEAM_ROLES {
            return Err(format!("roles: 1 to {MAX_TEAM_ROLES}"));
        }
        if self.roles.len() > self.max_members as usize {
            return Err(format!(
                "max_members: at least {}, one for each Role",
                self.roles.len()
            ));
        }
        if self.roles.iter().filter(|role| role.leader).count() != 1 {
            return Err("roles: exactly one is the Leader".into());
        }
        for (index, role) in self.roles.iter().enumerate() {
            if !valid_role_name(&role.name) {
                return Err(format!(
                    "roles[{index}].name: a lowercase letter, then lowercase letters, digits \
                     and -, at most {MAX_ROLE_NAME_BYTES} bytes, not ending in - and digits, \
                     neither leader nor requester"
                ));
            }
            if self.roles[..index]
                .iter()
                .any(|other| other.name == role.name)
            {
                return Err(format!("roles[{index}].name: {} is taken", role.name));
            }
            if !can_join_team(role.agent) {
                return Err(format!(
                    "roles[{index}].agent: {} has no Chat",
                    role.agent.label()
                ));
            }
            if role.description.len() > MAX_TEAM_DESCRIPTION_BYTES {
                return Err(format!(
                    "roles[{index}].description: at most {MAX_TEAM_DESCRIPTION_BYTES} bytes"
                ));
            }
            if role.prompt.len() > MAX_ROLE_PROMPT_BYTES {
                return Err(format!(
                    "roles[{index}].prompt: at most {MAX_ROLE_PROMPT_BYTES} bytes"
                ));
            }
        }
        Ok(())
    }
}

/// A Role's name is its first Member's, and the others' are `<role>-<n>`, so it cannot end like
/// one, nor be `leader`, `requester` or `user`, which messages name.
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

/// An Agent a Role can name: one with a Chat, since that is what a Member is (ADR 0120).
pub fn can_join_team(agent: AgentKind) -> bool {
    agent.chat().is_some()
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
            settings: RoleSettings::default(),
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
        // Only one with a Chat can be a Member.
        let mut silent = team(vec![role("lead", true)]);
        silent.roles[0].agent = AgentKind::Copilot;
        assert!(silent.validate().is_err());
        for roles in [
            vec![role("dev", false)],
            vec![role("lead", true), role("dev", true)],
            vec![role("lead", true), role("lead", false)],
        ] {
            assert!(team(roles).validate().is_err());
        }
        let mut crowded = team(vec![role("lead", true)]);
        crowded.max_members = MAX_TEAM_MEMBERS + 1;
        assert!(crowded.validate().is_err());
        let mut tight = team(vec![role("lead", true), role("dev", false)]);
        tight.max_members = 1;
        assert!(tight.validate().is_err());
        assert_eq!(tight.places(), 2);
    }
}
