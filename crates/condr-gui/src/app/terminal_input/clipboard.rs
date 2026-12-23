use super::*;
use condr_core::protocol::{CopySelection, PaneRequest};
use rust_i18n::t;

impl Condr {
    pub(in crate::app) fn copy_terminal_selection(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((selection, server_tracked)) = self.effective_selection(key, pane_id) else {
            return false;
        };
        let Some(columns) = self
            .terminal(key, pane_id)
            .map(|terminal| terminal.view.size.columns)
        else {
            return false;
        };
        if selection.selected_cell_range(columns).is_none() {
            return false;
        }

        let Some(connection) = self.connection_mut(key) else {
            return false;
        };
        // The Server's own selection also covers rows scrolled out of the viewport.
        let copied = connection.can_mutate()
            && !connection.model.exited().contains(&pane_id)
            && connection
                .outbox
                .call(PaneRequest::CopySelection(CopySelection {
                    pane_id,
                    selection: (!server_tracked).then_some(selection),
                }))
                .is_some();
        // A copy ends the selection. The Server reads it before this later Select clears it.
        if copied {
            if server_tracked {
                self.terminal_command(key, pane_id, TerminalCommand::Select(None));
            }
            self.clear_selection(cx);
        }
        copied
    }

    pub(in crate::app) fn set_copy_on_select(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.copy_on_select == enabled {
            return;
        }
        self.copy_on_select = enabled;
        self.save_copy_on_select(cx);
        cx.notify();
    }

    /// Copies the selection the Server was just sent, when copy on select is on. Unlike a
    /// copy the person asked for, it leaves the selection, which shows what was copied, and
    /// says nothing (ADR 0008).
    pub(super) fn copy_on_select(&mut self, key: ConnectionKey, pane_id: PaneId) {
        if !self.copy_on_select {
            return;
        }
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        if let Some(id) = connection
            .outbox
            .call(PaneRequest::CopySelection(CopySelection {
                pane_id,
                selection: None,
            }))
        {
            connection.quiet_copies.insert(id);
        }
    }

    /// The text a `CopySelection` answered with, on the clipboard. Copy on select leaves the
    /// clipboard alone for a selection of blanks, which nobody meant to copy.
    pub(in crate::app) fn selection_copied(
        &mut self,
        text: String,
        quiet: bool,
        cx: &mut Context<Self>,
    ) {
        if !quiet {
            self.write_terminal_copy(text, cx);
        } else if !text.trim().is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Cmd+C and the Edit menu's Copy. With nothing of Condr's to copy, the key goes on
    /// to the program: one that negotiated the kitty keyboard protocol receives Cmd+C
    /// itself, which Claude Code answers by copying its own selection, and any other
    /// receives nothing, as in Terminal.app and Ghostty.
    pub(in crate::app) fn copy_terminal_selection_or_forward_cmd_c(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) {
        if self.copy_terminal_selection(key, pane_id, cx) {
            return;
        }
        self.restart_cursor_blink(key, pane_id, cx);
        self.forward_key(
            key,
            pane_id,
            "c",
            TerminalKey::Character("c".into()),
            TerminalModifiers {
                platform: true,
                ..TerminalModifiers::default()
            },
            TerminalKeyEventKind::Press,
        );
    }

    /// Puts what a Pane copied on the clipboard, Condr's selection or a program's OSC 52,
    /// and says so once the clipboard holds it. A program clearing the clipboard, or a
    /// write the platform refused, says nothing.
    pub(in crate::app) fn write_terminal_copy(&self, text: String, cx: &mut Context<Self>) {
        struct TerminalCopied;

        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        // The platform reports no failure, so read back what landed.
        if text.is_empty() || cx.read_from_clipboard().and_then(|item| item.text()) != Some(text) {
            return;
        }
        // Deferred because the Window is unreachable during its own update.
        let handle = self.main_window();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                window.push_notification(
                    Notification::success(t!("terminal.copied")).id::<TerminalCopied>(),
                    cx,
                );
            });
        });
    }

    pub(in crate::app) fn paste_into_terminal(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) {
        self.clear_selection(cx);
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.terminal_command(key, pane_id, TerminalCommand::Paste(text));
        }
    }

    /// Returns whether a remote image-paste gesture was consumed (ADR 0012).
    pub(super) fn paste_clipboard_image(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(item) = cx.read_from_clipboard() else {
            return false;
        };
        let Some((format, bytes)) = item.entries().iter().find_map(|entry| match entry {
            gpui_kit::ClipboardEntry::Image(image) => {
                clipboard_image_format(image.format).map(|format| (format, &image.bytes))
            }
            _ => None,
        }) else {
            return false;
        };
        let Some(connection) = self.connection_mut(key) else {
            return false;
        };
        let (Some(server_id), Some(session_id)) =
            (connection.model.server_id(), connection.model.session_id())
        else {
            return false;
        };
        if !connection.can_mutate()
            || !connection.model.terminals().contains_key(&pane_id)
            || connection.model.exited().contains(&pane_id)
        {
            return false;
        }
        if bytes.len() > condr_core::protocol::MAX_CLIPBOARD_IMAGE_BYTES {
            self.report_error(t!("terminal.image_too_large"), cx);
            return true;
        }
        // The Pane is fixed here; a focus change while the upload is in flight must not
        // retarget it, which the message's own pane_id guarantees.
        if !connection.outbox.send(ClientMessage::PasteImage {
            server_id,
            session_id,
            pane_id,
            format,
            bytes: bytes.clone(),
        }) {
            return true;
        }
        connection.pasting_images.insert(pane_id);
        self.clear_selection(cx);
        // The header's "Pasting image…" must show now, not on the next terminal frame.
        cx.notify();
        true
    }
}

/// The image-paste gesture (ADR 0012), the key Claude Code pastes images with: `Ctrl+V`,
/// and `Alt+V` on Windows, where `Ctrl+V` pastes text.
pub(in crate::app) const IMAGE_PASTE_KEY: &str = if cfg!(windows) { "alt-v" } else { "ctrl-v" };

/// Whether `stroke` is [`IMAGE_PASTE_KEY`].
pub(in crate::app) fn is_image_paste_gesture(stroke: &Keystroke) -> bool {
    let modifiers = stroke.modifiers;
    stroke.key == "v"
        && modifiers.alt == cfg!(windows)
        && modifiers.control != cfg!(windows)
        && !modifiers.platform
        && !modifiers.shift
        && !modifiers.function
}

/// The wire format for a clipboard image, or `None` for one the Server does not stage.
pub(in crate::app) fn clipboard_image_format(
    format: gpui_kit::ImageFormat,
) -> Option<condr_core::protocol::ClipboardImageFormat> {
    use condr_core::protocol::ClipboardImageFormat as Wire;
    Some(match format {
        gpui_kit::ImageFormat::Png => Wire::Png,
        gpui_kit::ImageFormat::Jpeg => Wire::Jpeg,
        gpui_kit::ImageFormat::Gif => Wire::Gif,
        gpui_kit::ImageFormat::Webp => Wire::Webp,
        gpui_kit::ImageFormat::Bmp => Wire::Bmp,
        _ => return None,
    })
}

/// Prepare images on the connection's writer thread, preserving input order without
/// decoding on the UI thread. BMP clipboard data needs PNG for Agent image readers.
pub(in crate::app) fn prepare_clipboard_image(
    format: &mut condr_core::protocol::ClipboardImageFormat,
    bytes: &mut Vec<u8>,
) -> Result<(), String> {
    use condr_core::protocol::{ClipboardImageFormat, MAX_CLIPBOARD_IMAGE_BYTES};

    if bytes.len() > MAX_CLIPBOARD_IMAGE_BYTES {
        return Err(t!("terminal.image_too_large").into_owned());
    }
    if *format != ClipboardImageFormat::Bmp {
        return Ok(());
    }
    let mut reader = image::ImageReader::with_format(
        std::io::Cursor::new(bytes.as_slice()),
        image::ImageFormat::Bmp,
    );
    // A compressed BMP must not request unbounded decoded pixel storage.
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let png = reader
        .decode()
        .and_then(|decoded| {
            let mut output = std::io::Cursor::new(Vec::new());
            decoded.write_to(&mut output, image::ImageFormat::Png)?;
            Ok(output.into_inner())
        })
        .map_err(|error| t!("terminal.image_not_converted", error = error).into_owned())?;
    if png.len() > MAX_CLIPBOARD_IMAGE_BYTES {
        return Err(t!("terminal.converted_image_too_large").into_owned());
    }
    *format = ClipboardImageFormat::Png;
    *bytes = png;
    Ok(())
}
