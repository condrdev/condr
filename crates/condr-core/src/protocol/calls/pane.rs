//! `PaneService`'s requests and responses: a Pane's terminal as text.

use crate::{PaneId, TerminalSelection};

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

/// What a copy took; no text when nothing is selected.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalCopied {
    pub pane_id: PaneId,
    pub text: Option<String>,
}
