//! Terminal frames, input and the other requests about a Pane's terminal, and
//! `PaneService`'s messages (ADR 0104). The view and delta columns live beside the
//! hyperlink interning in `terminal/view/wire.rs`.

use super::*;
use crate::protocol::ClipboardImageFormat;
use crate::protocol::calls::{self as domain, CallPayload};
use crate::terminal::{
    decode_position, decode_selection, decode_size, encode_position, encode_selection,
};
use crate::{
    TerminalColors, TerminalCommand, TerminalKey, TerminalKeyEventKind, TerminalModifiers,
    TerminalMouseButton, TerminalMouseEvent, TerminalMousePosition, TerminalMouseWheel,
    TerminalScroll, TerminalSearchStep, TerminalSelectionUnit, TerminalView, TerminalViewDelta,
    TerminalViewFrame,
};

impl From<&TerminalViewFrame> for super::TerminalViewFrame {
    fn from(frame: &TerminalViewFrame) -> Self {
        use terminal_view_frame::Frame;
        Self {
            frame: Some(match frame {
                TerminalViewFrame::Full(view) => Frame::Full(view.into()),
                TerminalViewFrame::Delta(delta) => Frame::Delta(delta.into()),
            }),
        }
    }
}

impl TryFrom<super::TerminalViewFrame> for TerminalViewFrame {
    type Error = WireError;

    fn try_from(frame: super::TerminalViewFrame) -> WireResult<Self> {
        use terminal_view_frame::Frame;
        Ok(match member(frame.frame)? {
            Frame::Full(view) => Self::Full(TerminalView::try_from(view)?),
            Frame::Delta(delta) => Self::Delta(TerminalViewDelta::try_from(delta)?),
        })
    }
}

fn encode_modifiers(modifiers: TerminalModifiers) -> super::TerminalModifiers {
    super::TerminalModifiers {
        shift: modifiers.shift,
        alt: modifiers.alt,
        control: modifiers.control,
        platform: modifiers.platform,
    }
}

fn decode_modifiers(modifiers: Option<super::TerminalModifiers>) -> TerminalModifiers {
    let modifiers = modifiers.unwrap_or_default();
    TerminalModifiers {
        shift: modifiers.shift,
        alt: modifiers.alt,
        control: modifiers.control,
        platform: modifiers.platform,
    }
}

fn encode_mouse_position(position: TerminalMousePosition) -> super::TerminalMousePosition {
    super::TerminalMousePosition {
        row: position.row.into(),
        column: position.column.into(),
    }
}

fn decode_mouse_position(
    position: Option<super::TerminalMousePosition>,
) -> WireResult<TerminalMousePosition> {
    let position = required(position, "mouse position")?;
    Ok(TerminalMousePosition {
        row: narrow(position.row, "mouse row")?,
        column: narrow(position.column, "mouse column")?,
    })
}

fn encode_mouse_button(button: TerminalMouseButton) -> i32 {
    (match button {
        TerminalMouseButton::Left => super::TerminalMouseButton::Left,
        TerminalMouseButton::Middle => super::TerminalMouseButton::Middle,
        TerminalMouseButton::Right => super::TerminalMouseButton::Right,
    }) as i32
}

fn decode_mouse_button(raw: i32) -> WireResult<TerminalMouseButton> {
    Ok(match enum_value(raw, "mouse button")? {
        super::TerminalMouseButton::Unspecified => unreachable!("enum_value rejects 0"),
        super::TerminalMouseButton::Left => TerminalMouseButton::Left,
        super::TerminalMouseButton::Middle => TerminalMouseButton::Middle,
        super::TerminalMouseButton::Right => TerminalMouseButton::Right,
    })
}

fn encode_mouse(event: TerminalMouseEvent) -> super::TerminalMouseEvent {
    use terminal_mouse_event::Event;
    let event = match event {
        TerminalMouseEvent::Button {
            button,
            pressed,
            position,
            modifiers,
        } => Event::Button(TerminalMouseButtonEvent {
            button: encode_mouse_button(button),
            pressed,
            position: Some(encode_mouse_position(position)),
            modifiers: Some(encode_modifiers(modifiers)),
        }),
        TerminalMouseEvent::Motion {
            button,
            position,
            modifiers,
        } => Event::Motion(TerminalMouseMotionEvent {
            button: button.map(encode_mouse_button),
            position: Some(encode_mouse_position(position)),
            modifiers: Some(encode_modifiers(modifiers)),
        }),
        TerminalMouseEvent::Wheel {
            direction,
            amount,
            position,
            modifiers,
        } => Event::Wheel(TerminalMouseWheelEvent {
            direction: match direction {
                TerminalMouseWheel::Up => super::TerminalMouseWheel::Up,
                TerminalMouseWheel::Down => super::TerminalMouseWheel::Down,
                TerminalMouseWheel::Left => super::TerminalMouseWheel::Left,
                TerminalMouseWheel::Right => super::TerminalMouseWheel::Right,
            } as i32,
            amount: amount.into(),
            position: Some(encode_mouse_position(position)),
            modifiers: Some(encode_modifiers(modifiers)),
        }),
    };
    super::TerminalMouseEvent { event: Some(event) }
}

fn decode_mouse(event: super::TerminalMouseEvent) -> WireResult<TerminalMouseEvent> {
    use terminal_mouse_event::Event;
    Ok(match member(event.event)? {
        Event::Button(event) => TerminalMouseEvent::Button {
            button: decode_mouse_button(event.button)?,
            pressed: event.pressed,
            position: decode_mouse_position(event.position)?,
            modifiers: decode_modifiers(event.modifiers),
        },
        Event::Motion(event) => TerminalMouseEvent::Motion {
            button: event.button.map(decode_mouse_button).transpose()?,
            position: decode_mouse_position(event.position)?,
            modifiers: decode_modifiers(event.modifiers),
        },
        Event::Wheel(event) => TerminalMouseEvent::Wheel {
            direction: match enum_value(event.direction, "wheel direction")? {
                super::TerminalMouseWheel::Unspecified => unreachable!("enum_value rejects 0"),
                super::TerminalMouseWheel::Up => TerminalMouseWheel::Up,
                super::TerminalMouseWheel::Down => TerminalMouseWheel::Down,
                super::TerminalMouseWheel::Left => TerminalMouseWheel::Left,
                super::TerminalMouseWheel::Right => TerminalMouseWheel::Right,
            },
            amount: narrow(event.amount, "wheel amount")?,
            position: decode_mouse_position(event.position)?,
            modifiers: decode_modifiers(event.modifiers),
        },
    })
}

fn encode_key(key: &TerminalKey) -> super::TerminalKey {
    use super::TerminalNamedKey as Named;
    use terminal_key::Key;
    let named = |named: Named| Key::Named(named as i32);
    let key = match key {
        TerminalKey::Character(text) => Key::Character(text.clone()),
        TerminalKey::Function(number) => Key::Function((*number).into()),
        TerminalKey::Enter => named(Named::Enter),
        TerminalKey::Tab => named(Named::Tab),
        TerminalKey::BackTab => named(Named::BackTab),
        TerminalKey::Backspace => named(Named::Backspace),
        TerminalKey::Delete => named(Named::Delete),
        TerminalKey::Escape => named(Named::Escape),
        TerminalKey::Up => named(Named::Up),
        TerminalKey::Down => named(Named::Down),
        TerminalKey::Right => named(Named::Right),
        TerminalKey::Left => named(Named::Left),
        TerminalKey::Home => named(Named::Home),
        TerminalKey::End => named(Named::End),
        TerminalKey::PageUp => named(Named::PageUp),
        TerminalKey::PageDown => named(Named::PageDown),
        TerminalKey::Insert => named(Named::Insert),
    };
    super::TerminalKey { key: Some(key) }
}

fn decode_key(key: super::TerminalKey) -> WireResult<TerminalKey> {
    use super::TerminalNamedKey as Named;
    use terminal_key::Key;
    Ok(match member(key.key)? {
        Key::Character(text) => TerminalKey::Character(text),
        Key::Function(number) => TerminalKey::Function(narrow(number, "function key")?),
        Key::Named(raw) => match enum_value(raw, "key")? {
            Named::Unspecified => unreachable!("enum_value rejects 0"),
            Named::Enter => TerminalKey::Enter,
            Named::Tab => TerminalKey::Tab,
            Named::BackTab => TerminalKey::BackTab,
            Named::Backspace => TerminalKey::Backspace,
            Named::Delete => TerminalKey::Delete,
            Named::Escape => TerminalKey::Escape,
            Named::Up => TerminalKey::Up,
            Named::Down => TerminalKey::Down,
            Named::Right => TerminalKey::Right,
            Named::Left => TerminalKey::Left,
            Named::Home => TerminalKey::Home,
            Named::End => TerminalKey::End,
            Named::PageUp => TerminalKey::PageUp,
            Named::PageDown => TerminalKey::PageDown,
            Named::Insert => TerminalKey::Insert,
        },
    })
}

fn encode_key_event_kind(kind: TerminalKeyEventKind) -> i32 {
    (match kind {
        TerminalKeyEventKind::Press => super::TerminalKeyEventKind::Press,
        TerminalKeyEventKind::Repeat => super::TerminalKeyEventKind::Repeat,
        TerminalKeyEventKind::Release => super::TerminalKeyEventKind::Release,
    }) as i32
}

/// A peer from before event kinds leaves the field unset; both it and an unknown kind
/// are a press.
fn decode_key_event_kind(raw: i32) -> TerminalKeyEventKind {
    use super::TerminalKeyEventKind as Wire;
    match Wire::try_from(raw).unwrap_or(Wire::Press) {
        Wire::Unspecified | Wire::Press => TerminalKeyEventKind::Press,
        Wire::Repeat => TerminalKeyEventKind::Repeat,
        Wire::Release => TerminalKeyEventKind::Release,
    }
}

fn encode_scroll(scroll: TerminalScroll) -> super::TerminalScroll {
    use super::TerminalScrollTarget as Target;
    use terminal_scroll::Scroll;
    let target = |target: Target| Scroll::Target(target as i32);
    super::TerminalScroll {
        scroll: Some(match scroll {
            TerminalScroll::Lines(lines) => Scroll::Lines(lines),
            TerminalScroll::PageUp => target(Target::PageUp),
            TerminalScroll::PageDown => target(Target::PageDown),
            TerminalScroll::Top => target(Target::Top),
            TerminalScroll::Bottom => target(Target::Bottom),
            TerminalScroll::Row(row) => Scroll::Row(row),
        }),
    }
}

fn decode_scroll(scroll: super::TerminalScroll) -> WireResult<TerminalScroll> {
    use super::TerminalScrollTarget as Target;
    use terminal_scroll::Scroll;
    Ok(match member(scroll.scroll)? {
        Scroll::Lines(lines) => TerminalScroll::Lines(lines),
        Scroll::Row(row) => TerminalScroll::Row(row),
        Scroll::Target(raw) => match enum_value(raw, "scroll target")? {
            Target::Unspecified => unreachable!("enum_value rejects 0"),
            Target::PageUp => TerminalScroll::PageUp,
            Target::PageDown => TerminalScroll::PageDown,
            Target::Top => TerminalScroll::Top,
            Target::Bottom => TerminalScroll::Bottom,
        },
    })
}

impl From<&TerminalCommand> for super::TerminalCommand {
    fn from(command: &TerminalCommand) -> Self {
        use terminal_command::Command;
        let selection = |selection: &Option<crate::TerminalSelection>| TerminalSelectionCommand {
            selection: selection.map(encode_selection),
        };
        let command = match command {
            TerminalCommand::Key {
                key,
                modifiers,
                kind,
            } => Command::Key(TerminalKeyCommand {
                key: Some(encode_key(key)),
                modifiers: Some(encode_modifiers(*modifiers)),
                kind: encode_key_event_kind(*kind),
            }),
            TerminalCommand::Text(text) => Command::Text(text.clone()),
            TerminalCommand::Paste(text) => Command::Paste(text.clone()),
            TerminalCommand::Submit(text) => Command::Submit(text.clone()),
            TerminalCommand::Mouse(event) => Command::Mouse(encode_mouse(*event)),
            TerminalCommand::Focus(focused) => Command::Focus(*focused),
            TerminalCommand::Resize(size) => Command::Resize(super::TerminalSize {
                rows: size.rows.into(),
                columns: size.columns.into(),
                cell_width: size.cell_width.into(),
                cell_height: size.cell_height.into(),
            }),
            TerminalCommand::Scroll(scroll) => Command::Scroll(encode_scroll(*scroll)),
            TerminalCommand::Select(target) => Command::Select(selection(target)),
            TerminalCommand::SelectAt {
                position,
                display_offset,
                unit,
            } => Command::SelectAt(TerminalSelectAtCommand {
                position: Some(encode_position(*position)),
                display_offset: *display_offset,
                unit: match unit {
                    TerminalSelectionUnit::Word => super::TerminalSelectionUnit::Word,
                    TerminalSelectionUnit::Line => super::TerminalSelectionUnit::Line,
                } as i32,
            }),
            TerminalCommand::Copy { selection: target } => Command::Copy(selection(target)),
            TerminalCommand::Search(needle) => Command::Search(needle.clone()),
            TerminalCommand::SearchStep(step) => Command::SearchStep(match step {
                TerminalSearchStep::Older => super::TerminalSearchStep::Older,
                TerminalSearchStep::Newer => super::TerminalSearchStep::Newer,
            } as i32),
        };
        Self {
            command: Some(command),
        }
    }
}

impl TryFrom<super::TerminalCommand> for TerminalCommand {
    type Error = WireError;

    fn try_from(command: super::TerminalCommand) -> WireResult<Self> {
        use terminal_command::Command;
        Ok(match member(command.command)? {
            Command::Key(key) => Self::Key {
                key: decode_key(required(key.key, "key")?)?,
                modifiers: decode_modifiers(key.modifiers),
                kind: decode_key_event_kind(key.kind),
            },
            Command::Text(text) => Self::Text(text),
            Command::Paste(text) => Self::Paste(text),
            Command::Submit(text) => Self::Submit(text),
            Command::Mouse(event) => Self::Mouse(decode_mouse(event)?),
            Command::Focus(focused) => Self::Focus(focused),
            Command::Resize(size) => Self::Resize(decode_size(size)?),
            Command::Scroll(scroll) => Self::Scroll(decode_scroll(scroll)?),
            Command::Select(select) => {
                Self::Select(select.selection.map(decode_selection).transpose()?)
            }
            Command::SelectAt(select) => Self::SelectAt {
                position: decode_position(required(select.position, "selection position")?)?,
                display_offset: select.display_offset,
                unit: match enum_value(select.unit, "selection unit")? {
                    super::TerminalSelectionUnit::Unspecified => {
                        unreachable!("enum_value rejects 0")
                    }
                    super::TerminalSelectionUnit::Word => TerminalSelectionUnit::Word,
                    super::TerminalSelectionUnit::Line => TerminalSelectionUnit::Line,
                },
            },
            Command::Copy(copy) => Self::Copy {
                selection: copy.selection.map(decode_selection).transpose()?,
            },
            Command::Search(needle) => Self::Search(needle),
            Command::SearchStep(raw) => Self::SearchStep(match enum_value(raw, "search step")? {
                super::TerminalSearchStep::Unspecified => unreachable!("enum_value rejects 0"),
                super::TerminalSearchStep::Older => TerminalSearchStep::Older,
                super::TerminalSearchStep::Newer => TerminalSearchStep::Newer,
            }),
        })
    }
}

pub(super) fn encode_image_format(format: ClipboardImageFormat) -> i32 {
    (match format {
        ClipboardImageFormat::Png => super::ClipboardImageFormat::Png,
        ClipboardImageFormat::Jpeg => super::ClipboardImageFormat::Jpeg,
        ClipboardImageFormat::Gif => super::ClipboardImageFormat::Gif,
        ClipboardImageFormat::Webp => super::ClipboardImageFormat::Webp,
        ClipboardImageFormat::Bmp => super::ClipboardImageFormat::Bmp,
    }) as i32
}

pub(super) fn decode_image_format(raw: i32) -> WireResult<ClipboardImageFormat> {
    Ok(match enum_value(raw, "image format")? {
        super::ClipboardImageFormat::Unspecified => unreachable!("enum_value rejects 0"),
        super::ClipboardImageFormat::Png => ClipboardImageFormat::Png,
        super::ClipboardImageFormat::Jpeg => ClipboardImageFormat::Jpeg,
        super::ClipboardImageFormat::Gif => ClipboardImageFormat::Gif,
        super::ClipboardImageFormat::Webp => ClipboardImageFormat::Webp,
        super::ClipboardImageFormat::Bmp => ClipboardImageFormat::Bmp,
    })
}

pub(super) fn encode_terminal_colors(colors: &TerminalColors) -> super::TerminalColors {
    super::TerminalColors {
        foreground: colors.foreground,
        background: colors.background,
        cursor: colors.cursor,
        ansi: colors.ansi.to_vec(),
    }
}

pub(super) fn decode_terminal_colors(colors: super::TerminalColors) -> WireResult<TerminalColors> {
    let rgb = |value: u32| value & 0xff_ffff;
    Ok(TerminalColors {
        foreground: rgb(colors.foreground),
        background: rgb(colors.background),
        cursor: rgb(colors.cursor),
        // A newer peer may send more than the 16 (ADR 0028).
        ansi: colors
            .ansi
            .get(..16)
            .and_then(|ansi| <[u32; 16]>::try_from(ansi).ok())
            .ok_or_else(|| malformed("terminal colours need 16 ANSI colours"))?
            .map(rgb),
    })
}

impl CallPayload for domain::ReadPane {
    type Wire = ReadPane;

    fn to_wire(&self) -> Result<ReadPane, String> {
        Ok(ReadPane {
            pane_id: self.pane_id.as_u64(),
            lines: self.lines,
            ..Default::default()
        })
    }

    fn from_wire(wire: ReadPane) -> WireResult<Self> {
        Ok(Self {
            pane_id: pane(wire.pane_id),
            lines: wire.lines,
        })
    }
}

impl CallPayload for domain::PaneText {
    type Wire = PaneText;

    fn to_wire(&self) -> Result<PaneText, String> {
        Ok(PaneText {
            pane_id: self.pane_id.as_u64(),
            text: self.text.clone(),
        })
    }

    fn from_wire(wire: PaneText) -> WireResult<Self> {
        Ok(Self {
            pane_id: pane(wire.pane_id),
            text: wire.text,
        })
    }
}

impl CallPayload for domain::CopySelection {
    type Wire = CopySelection;

    fn to_wire(&self) -> Result<CopySelection, String> {
        Ok(CopySelection {
            pane_id: self.pane_id.as_u64(),
            selection: self.selection.map(encode_selection),
        })
    }

    fn from_wire(wire: CopySelection) -> WireResult<Self> {
        Ok(Self {
            pane_id: pane(wire.pane_id),
            selection: wire.selection.map(decode_selection).transpose()?,
        })
    }
}

impl CallPayload for domain::SendInput {
    type Wire = SendInput;

    fn to_wire(&self) -> Result<SendInput, String> {
        Ok(SendInput {
            pane_id: self.pane_id.as_u64(),
            commands: self.commands.iter().map(Into::into).collect(),
        })
    }

    fn from_wire(wire: SendInput) -> WireResult<Self> {
        Ok(Self {
            pane_id: pane(wire.pane_id),
            commands: wire
                .commands
                .into_iter()
                .map(TryInto::try_into)
                .collect::<WireResult<_>>()?,
        })
    }
}

impl CallPayload for domain::TerminalCopied {
    type Wire = TerminalCopied;

    fn to_wire(&self) -> Result<TerminalCopied, String> {
        Ok(TerminalCopied {
            pane_id: self.pane_id.as_u64(),
            text: self.text.clone(),
        })
    }

    fn from_wire(wire: TerminalCopied) -> WireResult<Self> {
        Ok(Self {
            pane_id: pane(wire.pane_id),
            text: wire.text,
        })
    }
}
