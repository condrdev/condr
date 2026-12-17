//! `PaneService`'s request and response: a Pane's terminal as text.

use crate::PaneId;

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
