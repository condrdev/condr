use super::{TerminalPosition, TerminalSelection, TerminalSelectionUnit, TerminalSize};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct TerminalModifiers {
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
    pub platform: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TerminalMouseButton {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TerminalMouseWheel {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TerminalMousePosition {
    pub row: u16,
    pub column: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TerminalMouseEvent {
    Button {
        button: TerminalMouseButton,
        pressed: bool,
        position: TerminalMousePosition,
        modifiers: TerminalModifiers,
    },
    Motion {
        button: Option<TerminalMouseButton>,
        position: TerminalMousePosition,
        modifiers: TerminalModifiers,
    },
    Wheel {
        direction: TerminalMouseWheel,
        amount: u16,
        position: TerminalMousePosition,
        modifiers: TerminalModifiers,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TerminalKey {
    Character(String),
    Enter,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Escape,
    Up,
    Down,
    Right,
    Left,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Function(u8),
}

/// What happened to a key. Only a program that asked for kitty event types tells a
/// repeat from a press or sees a release.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TerminalKeyEventKind {
    Press,
    Repeat,
    Release,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TerminalScroll {
    Lines(i32),
    PageUp,
    PageDown,
    Top,
    Bottom,
    /// The viewport's top row, counted from the top of the scrollback (ADR 0077).
    Row(u32),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TerminalCommand {
    Key {
        key: TerminalKey,
        modifiers: TerminalModifiers,
        kind: TerminalKeyEventKind,
    },
    Text(String),
    Paste(String),
    /// `Paste`, then Return once the program has had time to take the paste, as one unit
    /// no other input can split: a TUI's paste detector absorbs a Return that follows at
    /// once, leaving the text in its composer unsubmitted.
    Submit(String),
    Mouse(TerminalMouseEvent),
    Focus(bool),
    Resize(TerminalSize),
    Scroll(TerminalScroll),
    /// Replaces the Server-tracked selection; `None` clears it.
    Select(Option<TerminalSelection>),
    /// Replaces the Server-tracked selection with the word or line around a viewport cell.
    SelectAt {
        position: TerminalPosition,
        display_offset: u32,
        unit: TerminalSelectionUnit,
    },
    /// A 0.3.5 peer's flat `CopySelection`, which `protocol::compat` serves and sends as
    /// the Call (ADR 0104), compat(0.3.5).
    Copy {
        selection: Option<TerminalSelection>,
    },
    /// Sets the Pane's search; an empty needle ends it (ADR 0077).
    Search(String),
    /// Selects the search's next match and scrolls to it when it is off screen.
    SearchStep(TerminalSearchStep),
}

impl TerminalCommand {
    /// Whether someone types: a key, text or a paste.
    pub fn is_typed(&self) -> bool {
        match self {
            Self::Key { kind, .. } => *kind != TerminalKeyEventKind::Release,
            Self::Text(_) | Self::Paste(_) | Self::Submit(_) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TerminalSearchStep {
    /// Up from the prompt, into the history.
    Older,
    Newer,
}
