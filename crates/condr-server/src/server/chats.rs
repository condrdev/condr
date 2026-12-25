//! Chats (ADR 0115): the conversation a Pane presents to one Agent, which the Server drives
//! through the agent CLI's own structured protocol.

pub(super) mod adapter;
mod claude;
mod codex;
pub(super) mod conversation;
