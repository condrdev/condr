//! Chats (ADR 0115): the conversation a Pane presents to one Agent, which the Server drives
//! through the agent CLI's own structured protocol.

pub(super) mod adapter;
mod chat;
mod claude;
mod codex;
pub(super) mod conversation;
#[cfg(test)]
pub(super) mod fake;
mod requests;
pub(crate) mod stored;
mod talk;
