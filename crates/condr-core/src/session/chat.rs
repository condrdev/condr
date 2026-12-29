//! What the Session keeps of a Chat, and the names of a place in its conversation.

use crate::AgentKind;
use std::path::PathBuf;

macro_rules! text_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(String);

        impl $name {
            pub fn new(id: impl Into<String>) -> Self {
                Self(id.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(&self.0)
            }
        }
    };
}

pub(crate) use text_id;

text_id!(
    /// A Turn's id: the CLI's own, else the id of the message that began it, else its
    /// adapter's.
    TurnId
);

/// The little of a Chat the Session keeps (ADR 0115): the CLI has the conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatContent {
    pub agent: AgentKind,
    /// Where its Agent works, fixed when the Chat started.
    pub directory: PathBuf,
    /// The Agent Conversation, `None` before the first message.
    pub session_id: Option<String>,
    pub title: Option<String>,
    /// What was changed in this Chat, given again whenever its process starts; `None`
    /// follows the CLI's own settings.
    pub mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
    pub ultracode: Option<bool>,
    /// The conversation it branches off from, until its CLI has the new one.
    pub fork_of: Option<ForkPoint>,
}

/// A place in another conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForkPoint {
    pub session_id: String,
    pub until: Until,
}

impl ChatContent {
    pub fn new(agent: AgentKind, directory: PathBuf) -> Self {
        Self {
            agent,
            directory,
            session_id: None,
            title: None,
            mode: None,
            model: None,
            effort: None,
            speed: None,
            ultracode: None,
            fork_of: None,
        }
    }

    pub(super) fn valid(&self) -> bool {
        let fork_of = self.fork_of.as_ref().map(|fork| fork.session_id.as_str());
        let mut ids = self.session_id.as_deref().into_iter().chain(fork_of);
        ids.all(crate::agent::valid_session_id)
    }
}

/// The part of a conversation that ends with a Turn.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Until {
    pub last: TurnId,
    /// The Turn after it, where there is one: a CLI may have no `last` by that id, one its
    /// Agent began by itself.
    pub next: Option<TurnId>,
}

impl Until {
    /// The first of a conversation's Turns, `turns` oldest first, that comes after this part,
    /// if one does; `None` where the conversation has not what the part names.
    pub fn after<'a>(&self, turns: &[&'a TurnId]) -> Option<Option<&'a TurnId>> {
        let at = |id: &TurnId| turns.iter().position(|turn| *turn == id);
        let after = match (at(&self.last), &self.next) {
            (Some(last), _) => last + 1,
            (None, Some(next)) => at(next)?,
            // It was the last by another id.
            (None, None) => turns.len(),
        };
        Some(turns.get(after).copied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_ends_where_its_last_turn_does_by_either_of_its_neighbours() {
        let turns = ["a", "b", "c"].map(TurnId::new);
        let turns: Vec<&TurnId> = turns.iter().collect();
        let after = |last: &str, next: Option<&str>| {
            let until = Until {
                last: TurnId::new(last),
                next: next.map(TurnId::new),
            };
            let after = until.after(&turns);
            after.map(|turn| turn.map(ToString::to_string))
        };
        assert_eq!(after("a", Some("b")), Some(Some("b".into())));
        // Another came between since, which is no part of it.
        assert_eq!(after("a", Some("c")), Some(Some("b".into())));
        assert_eq!(after("c", None), Some(None));
        assert_eq!(after("its own", Some("c")), Some(Some("c".into())));
        assert_eq!(after("its own", None), Some(None));
        assert_eq!(after("its own", Some("gone")), None);
    }
}
