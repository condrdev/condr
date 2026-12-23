//! `PaneService`'s requests and responses: a Pane's terminal as text, and input to it.

use crate::{PaneId, TerminalCommand, TerminalSelection};

/// The last `lines` rows of a Pane as plain text, scrollback included.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadPane {
    pub pane_id: PaneId,
    pub lines: u32,
}

/// A Pane's rows joined by newline, trailing blank rows dropped.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaneText {
    pub pane_id: PaneId,
    pub text: String,
}

/// The text of a Pane's selection: the Server-tracked one, or an explicit viewport range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CopySelection {
    pub pane_id: PaneId,
    pub selection: Option<TerminalSelection>,
}

/// Terminal commands for one Pane, run in order: how the CLI types. Answered once the
/// terminal has taken them all, or with the first it did not.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SendInput {
    pub pane_id: PaneId,
    pub commands: Vec<TerminalCommand>,
}

/// What a copy took; no text when nothing is selected.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalCopied {
    pub pane_id: PaneId,
    pub text: Option<String>,
}
