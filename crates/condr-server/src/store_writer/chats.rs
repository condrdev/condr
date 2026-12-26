//! The Chats' tables (ADR 0115).

use crate::server::stored_chats::{ChatRow, MessageRow, MessageState, Replaces, StoredChat};
use condr_core::chat::{EntryId, MessageId, Sender, TurnId, Until};
use condr_core::protocol::{
    decode_chat_message, decode_chat_sender, encode_chat_message, encode_chat_sender,
};
use condr_core::{PaneId, ProcessIdentity};
use rusqlite::{Connection, params};
use std::collections::BTreeMap;

const STATES: [(MessageState, &str); 4] = [
    (MessageState::Queued, "queued"),
    (MessageState::Sent, "sent"),
    (MessageState::Delivered, "delivered"),
    (MessageState::Unconfirmed, "unconfirmed"),
];

pub(super) fn write(connection: &Connection, pane: PaneId, row: &ChatRow) -> rusqlite::Result<()> {
    let (turn, message) = row.turn.clone().unzip();
    connection.execute(
        "INSERT OR REPLACE INTO chats (pane, pid, started_at, turn, turn_message, failure) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            pane.as_u64() as i64,
            row.process.map(|process| process.pid),
            row.process.map(|process| process.started_at as i64),
            turn,
            message.flatten().map(|id| *id.as_bytes()),
            row.failure,
        ],
    )?;
    Ok(())
}

pub(super) fn forget(connection: &Connection, pane: PaneId) -> rusqlite::Result<()> {
    for table in ["chats", "chat_messages", "chat_answers"] {
        connection.execute(
            &format!("DELETE FROM {table} WHERE pane = ?1"),
            [pane.as_u64() as i64],
        )?;
    }
    Ok(())
}

pub(super) fn write_message(
    connection: &Connection,
    pane: PaneId,
    id: MessageId,
    row: Option<&MessageRow>,
) -> rusqlite::Result<()> {
    let pane = pane.as_u64() as i64;
    let Some(row) = row else {
        connection.execute(
            "DELETE FROM chat_messages WHERE pane = ?1 AND id = ?2",
            params![pane, id.as_bytes()],
        )?;
        return Ok(());
    };
    let state = STATES.iter().find(|(state, _)| *state == row.state);
    let replaces = row.replaces.as_ref();
    let until = replaces.and_then(|replaces| replaces.until.as_ref());
    let next = until.and_then(|until| until.next.as_ref());
    connection.execute(
        "INSERT OR REPLACE INTO chat_messages \
         (pane, id, state, position, queued_at, sender, parts, replaces, last_turn, next_turn) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            pane,
            id.as_bytes(),
            state.expect("every state has a name").1,
            row.position,
            row.queued_at as i64,
            encode_chat_sender(&row.sender),
            row.parts.as_deref().map(encode_chat_message),
            replaces.map(|replaces| replaces.entry.as_str()),
            until.map(|until| until.last.as_str()),
            next.map(TurnId::as_str),
        ],
    )?;
    Ok(())
}

pub(super) fn write_answer(
    connection: &Connection,
    pane: PaneId,
    request: &EntryId,
    sender: Option<&Sender>,
) -> rusqlite::Result<()> {
    let pane = pane.as_u64() as i64;
    match sender {
        Some(sender) => connection.execute(
            "INSERT OR REPLACE INTO chat_answers (pane, request, sender) VALUES (?1, ?2, ?3)",
            params![pane, request.as_str(), encode_chat_sender(sender)],
        )?,
        None => connection.execute(
            "DELETE FROM chat_answers WHERE pane = ?1 AND request = ?2",
            params![pane, request.as_str()],
        )?,
    };
    Ok(())
}

/// Every Chat's rows. A message or an answer this build cannot read is left out, and said
/// in the log.
pub(super) fn read(connection: &Connection) -> rusqlite::Result<BTreeMap<PaneId, StoredChat>> {
    let mut chats: BTreeMap<PaneId, StoredChat> = BTreeMap::new();
    let pane = |id: i64| PaneId::from_u64(id as u64);

    let mut statement = connection
        .prepare("SELECT pane, pid, started_at, turn, turn_message, failure FROM chats")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let pid: Option<u32> = row.get(1)?;
        let started_at: Option<i64> = row.get(2)?;
        let turn: Option<String> = row.get(3)?;
        let message: Option<[u8; 16]> = row.get(4)?;
        chats.entry(pane(row.get(0)?)).or_default().row = ChatRow {
            process: pid
                .zip(started_at)
                .map(|(pid, started_at)| ProcessIdentity {
                    pid,
                    started_at: started_at as u64,
                }),
            turn: turn.map(|turn| (turn, message.map(MessageId::from_bytes))),
            failure: row.get(5)?,
        };
    }

    let mut statement = connection.prepare(
        "SELECT pane, id, state, position, queued_at, sender, parts, replaces, last_turn, \
         next_turn FROM chat_messages ORDER BY position",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let state: String = row.get(2)?;
        let sender: Vec<u8> = row.get(5)?;
        let parts: Option<Vec<u8>> = row.get(6)?;
        let state = STATES.iter().find(|(_, name)| *name == state);
        let decoded = decode_chat_sender(&sender).and_then(|sender| {
            let parts = parts.as_deref().map(decode_chat_message).transpose()?;
            let (state, _) = state.ok_or("a state this build does not know")?;
            Ok((*state, sender, parts))
        });
        let replaces: Option<String> = row.get(7)?;
        let last: Option<String> = row.get(8)?;
        let next: Option<String> = row.get(9)?;
        match decoded {
            Ok((state, sender, parts)) => {
                let message = MessageRow {
                    state,
                    position: row.get(3)?,
                    queued_at: row.get::<_, i64>(4)? as u64,
                    sender,
                    parts,
                    replaces: replaces.map(|entry| Replaces {
                        entry: EntryId::new(entry),
                        until: last.map(|last| Until {
                            last: TurnId::new(last),
                            next: next.map(TurnId::new),
                        }),
                    }),
                };
                let messages = &mut chats.entry(pane(row.get(0)?)).or_default().messages;
                messages.push((MessageId::from_bytes(row.get(1)?), message));
            }
            Err(error) => tracing::error!("skipped a Chat's message: {error}"),
        }
    }

    let mut statement = connection.prepare("SELECT pane, request, sender FROM chat_answers")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let sender: Vec<u8> = row.get(2)?;
        match decode_chat_sender(&sender) {
            Ok(sender) => {
                let answers = &mut chats.entry(pane(row.get(0)?)).or_default().answers;
                answers.push((EntryId::new(row.get::<_, String>(1)?), sender));
            }
            Err(error) => tracing::error!("skipped a Chat's answer: {error}"),
        }
    }
    Ok(chats)
}
