//! Going back in a conversation (ADR 0115): which message can be edited, which sends it anew
//! in its own place. The Server and every Client ask here.

use super::{ChatAbilities, Entry, EntryContent, MarkerKind, SenderKind, plain_text};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Editing {
    Possible,
    /// The conversation was compacted since, and its Agent cannot go back past that.
    Compacted,
    /// It began no Turn of its own, is a command or Condr's own, or its Agent goes back to
    /// no message.
    No,
}

/// Whether the message `entry` can be edited, `compacted` being [`last_compaction`].
pub fn editing(entry: &Entry, abilities: ChatAbilities, compacted: Option<i64>) -> Editing {
    let EntryContent::User(message) = &entry.content else {
        return Editing::No;
    };
    let sender = message.sender.as_ref().map(|sender| sender.kind);
    if !abilities.edit
        || entry.turn.is_none()
        || entry.parent.is_some()
        || entry.cut.is_some()
        || message.steered
        || message.unconfirmed
        || sender == Some(SenderKind::Condr)
        || is_command(&plain_text(&message.parts))
    {
        Editing::No
    } else if !abilities.edit_compacted && compacted.is_some_and(|order| order > entry.order) {
        Editing::Compacted
    } else {
        Editing::Possible
    }
}

/// Where the conversation was compacted last.
pub fn last_compaction<'a>(entries: impl DoubleEndedIterator<Item = &'a Entry>) -> Option<i64> {
    let mut entries = entries.rev().filter(|entry| {
        matches!(&entry.content, EntryContent::Marker(marker) if marker.kind == MarkerKind::Compacted)
    });
    entries.next().map(|entry| entry.order)
}

/// Whether a message reads as a command, whose name no path has.
fn is_command(text: &str) -> bool {
    let name = text.trim_start().strip_prefix('/');
    let name = name.and_then(|rest| rest.split(char::is_whitespace).next());
    name.is_some_and(|name| !name.is_empty() && !name.contains('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{
        EntryId, EntryStatus, Marker, MessagePart, Origin, Sender, TurnId, UserMessage,
    };

    fn entry(order: i64, content: EntryContent) -> Entry {
        Entry {
            id: EntryId::new(order.to_string()),
            order,
            turn: Some(TurnId::new("turn")),
            parent: None,
            at: None,
            ended_at: None,
            status: EntryStatus::Completed,
            summary: String::new(),
            cut: None,
            content,
        }
    }

    fn message(text: &str) -> UserMessage {
        UserMessage {
            id: None,
            sender: None,
            parts: vec![MessagePart::Text(text.into())],
            steered: false,
            unconfirmed: false,
        }
    }

    #[test]
    fn only_a_message_that_began_a_turn_can_be_edited() {
        let all = ChatAbilities {
            edit: true,
            edit_compacted: true,
            ..ChatAbilities::default()
        };
        let can = |entry: &Entry| editing(entry, all, None) == Editing::Possible;
        let said = |message| entry(1, EntryContent::User(message));
        let sent_by = |kind| {
            let sender = Sender {
                kind,
                name: None,
                origin: Origin::Cli,
            };
            said(UserMessage {
                sender: Some(sender),
                ..message("fix it")
            })
        };
        assert!(can(&said(message("fix it"))));
        assert!(can(&said(message("/usr/bin/env is missing"))));
        assert!(can(&sent_by(SenderKind::Agent)));
        for fixed in [
            said(message("/compact")),
            said(message(" /review the parser")),
            sent_by(SenderKind::Condr),
            said(UserMessage {
                steered: true,
                ..message("also this")
            }),
            said(UserMessage {
                unconfirmed: true,
                ..message("fix it")
            }),
            Entry {
                turn: None,
                ..said(message("fix it"))
            },
            Entry {
                cut: Some(1),
                ..said(message("fix it"))
            },
            Entry {
                parent: Some(EntryId::new("0")),
                ..said(message("fix it"))
            },
            entry(1, EntryContent::Answer { text: "ok".into() }),
        ] {
            assert!(!can(&fixed), "{fixed:?}");
        }
        let none = ChatAbilities::default();
        assert_eq!(editing(&said(message("fix it")), none, None), Editing::No);
    }

    #[test]
    fn a_compaction_is_a_bar_only_to_an_agent_that_cannot_pass_it() {
        let compacted = entry(
            2,
            EntryContent::Marker(Marker {
                kind: MarkerKind::Compacted,
                text: String::new(),
                by: None,
            }),
        );
        let [before, after] = [1, 3].map(|order| entry(order, EntryContent::User(message("a"))));
        let at = last_compaction([&before, &compacted, &after].into_iter());
        assert_eq!(at, Some(2));
        let short = ChatAbilities {
            edit: true,
            ..ChatAbilities::default()
        };
        assert_eq!(editing(&before, short, at), Editing::Compacted);
        assert_eq!(editing(&after, short, at), Editing::Possible);
        let far = ChatAbilities {
            edit_compacted: true,
            ..short
        };
        assert_eq!(editing(&before, far, at), Editing::Possible);
    }
}
