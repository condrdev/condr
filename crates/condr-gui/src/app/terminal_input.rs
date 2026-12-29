mod clipboard;
mod mouse;
mod selection;

use super::*;
use rust_i18n::t;
use std::borrow::Cow;

#[cfg(test)]
pub(super) use clipboard::clipboard_image_format;
pub(super) use clipboard::{IMAGE_PASTE_KEY, is_image_paste_gesture, prepare_clipboard_image};
#[cfg(test)]
pub(super) use mouse::next_hovered_link;
pub(super) use mouse::{ReportedTerminalMouse, ReportedTerminalMouseMotion};
pub(super) use selection::LocalTerminalSelection;

/// A size this window sent for a Pane and has not yet seen a frame carry. The Server drops
/// it while another Client holds the sizing (ADR 0036); past a heartbeat it was most likely
/// dropped, and an active window sends it again (ADR 0041).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PendingSize {
    pub(crate) size: TerminalSize,
    sent: Instant,
}

impl PendingSize {
    pub(crate) fn new(size: TerminalSize) -> Self {
        Self {
            size,
            sent: Instant::now(),
        }
    }

    #[cfg(test)]
    pub(crate) fn sent_at(size: TerminalSize, sent: Instant) -> Self {
        Self { size, sent }
    }

    #[cfg(test)]
    pub(crate) fn sent(&self) -> Instant {
        self.sent
    }

    /// Whether this size still stands for the window: sent within the last heartbeat, or
    /// the window is in the background, which sends nothing again (ADR 0041).
    fn stands(&self, active: bool) -> bool {
        !active || self.sent.elapsed() < condr_core::protocol::HEARTBEAT_INTERVAL
    }
}

/// One window's terminal interaction state. Every retained owner is scoped to its Device.
#[derive(Default)]
pub(super) struct TerminalInputState {
    pub(super) target: Option<(ConnectionKey, PaneId)>,
    pub(super) selection: Option<LocalTerminalSelection>,
    pub(super) hovered_link: Option<(ConnectionKey, PaneId, HoveredTerminalLink)>,
    pub(super) pressed_link: Option<(ConnectionKey, PaneId, HoveredTerminalLink)>,
    pub(super) mouse_capture: Option<ReportedTerminalMouse>,
    pub(super) mouse_motion: Option<ReportedTerminalMouseMotion>,
    pub(super) focused: Option<(ConnectionKey, PaneId)>,
    pub(super) reported_focus: Option<(ConnectionKey, PaneId)>,
    /// The Pane marked unread while it was in front, which stays so until another one is
    /// looked at or its row is clicked (ADR 0118).
    pub(super) kept_unread: Option<(ConnectionKey, PaneId)>,
    /// Only releases for key presses actually sent to the current Pane may follow them.
    pub(super) forwarded_keys: HashMap<String, (ConnectionKey, PaneId, TerminalKey)>,
    pub(super) composition: Option<TerminalComposition>,
    /// The preedit owner closed, but the OS may still commit it. Keep only this marker
    /// until that commit, an unmark, or a new preedit starts.
    pub(super) cancelled_composition: bool,
}

impl TerminalInputState {
    fn set_focused(&mut self, focused: Option<(ConnectionKey, PaneId)>) -> bool {
        if self.focused == focused {
            return false;
        }
        self.focused = focused;
        // A key let go of elsewhere is never released here.
        self.forwarded_keys.clear();
        true
    }

    /// Frames for `pane_ids` on `key` were applied: a committed selection the Server now
    /// carries hands over to it, a drag follows the scroll, a mouse report the program no
    /// longer tracks ends, and a hovered link is looked up again in the new text.
    pub(super) fn frames_applied(
        &mut self,
        key: ConnectionKey,
        pane_ids: &[PaneId],
        terminals: &HashMap<PaneId, ClientTerminal>,
    ) {
        if let Some(selection) = &mut self.selection
            && selection.connection_key == key
            && pane_ids.contains(&selection.pane_id)
        {
            let server_selection = terminals[&selection.pane_id].view.selection;
            if selection.committed && server_selection.is_some() {
                // The Server's frame now carries this selection; a frame that was already in
                // flight before the Select keeps the local bridge.
                self.selection = None;
            } else if !selection.committed {
                selection.range.display_offset = terminals[&selection.pane_id].view.display_offset;
            }
        }
        if self.mouse_motion.is_some_and(|motion| {
            motion.connection_key == key
                && pane_ids.contains(&motion.pane_id)
                && terminals
                    .get(&motion.pane_id)
                    .is_some_and(|terminal| terminal.view.mouse_tracking != motion.mouse_tracking)
        }) {
            self.mouse_motion = None;
        }
        if let Some((hover_key, hover_pane, hovered)) = self.hovered_link.take() {
            self.hovered_link = if hover_key == key && pane_ids.contains(&hover_pane) {
                terminals
                    .get(&hover_pane)
                    .and_then(|terminal| {
                        link_at(
                            &terminal.view,
                            hovered.position.row,
                            hovered.position.column,
                        )
                    })
                    .map(|link| (hover_key, hover_pane, link))
            } else {
                Some((hover_key, hover_pane, hovered))
            };
        }
    }

    /// Used both when Panes close and when a Device's authority changes. No terminal
    /// command is sent to an owner that has gone; normal focus synchronization follows.
    pub(super) fn retain_panes(&mut self, keep: impl Fn(ConnectionKey, PaneId) -> bool) {
        self.target = self.target.filter(|&(key, pane)| keep(key, pane));
        self.focused = self.focused.filter(|&(key, pane)| keep(key, pane));
        self.reported_focus = self.reported_focus.filter(|&(key, pane)| keep(key, pane));
        self.kept_unread = self.kept_unread.filter(|&(key, pane)| keep(key, pane));
        self.selection = self
            .selection
            .filter(|value| keep(value.connection_key, value.pane_id));
        self.hovered_link = self
            .hovered_link
            .take()
            .filter(|(key, pane, _)| keep(*key, *pane));
        self.pressed_link = self
            .pressed_link
            .take()
            .filter(|(key, pane, _)| keep(*key, *pane));
        self.mouse_capture = self
            .mouse_capture
            .filter(|value| keep(value.connection_key, value.pane_id));
        self.mouse_motion = self
            .mouse_motion
            .filter(|value| keep(value.connection_key, value.pane_id));
        self.forwarded_keys
            .retain(|_, (key, pane, _)| keep(*key, *pane));
        if self.composition.as_ref().is_some_and(|value| {
            let (key, pane) = value.target();
            !keep(key, pane)
        }) {
            self.composition = None;
            self.cancelled_composition = true;
        }
    }
}

impl Condr {
    /// A batch of terminal frames from the Device at `index`: the model takes them, input
    /// state and pending sizes follow, and only the Panels they touched repaint.
    pub(super) fn terminal_frames_received(
        &mut self,
        index: usize,
        batch: condr_core::protocol::TerminalFrameBatch,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        let connection = &mut self.connections[index];
        let key = connection.key;
        let Some(pane_ids) = connection
            .model
            .apply_terminal_frames(batch, |message| connection.outbox.send(message))
        else {
            // A Bootstrap is on its way.
            return IncomingEffect {
                notify: true,
                ..IncomingEffect::default()
            };
        };
        if pane_ids.iter().any(|pane_id| {
            self.connections[index]
                .model
                .terminals()
                .get(pane_id)
                .is_some_and(|terminal| !terminal.view.images.is_empty())
        }) {
            self.fetch_terminal_images(key, cx);
        }
        let terminals = &self.connections[index].model.terminals();
        self.terminal_input
            .frames_applied(key, &pane_ids, terminals);
        for pane_id in &pane_ids {
            let terminal_size = terminals
                .get(pane_id)
                .expect("applied terminal still exists")
                .view
                .size;
            let pending_key = (key, *pane_id);
            if self
                .pending_sizes
                .get(&pending_key)
                .is_some_and(|pending| pending.size == terminal_size)
            {
                self.pending_sizes.remove(&pending_key);
            }
        }
        // A visual frame notifies only the Panels it touched. GPUI still renders their
        // ancestors up to `Condr` again, so what `Condr` builds must not be rebuilt per
        // frame: the sidebar is a cached view (ADR 0068).
        for pane_id in &pane_ids {
            if let Some(panel) = self.panels.get(&(key, *pane_id)) {
                panel.update(cx, |_, cx| cx.notify());
            }
        }
        IncomingEffect::default()
    }

    pub(crate) fn resize_terminal(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        size: TerminalSize,
        active: bool,
        cx: &mut Context<Self>,
    ) {
        // A preview in Tasks mode's interaction area sizes nothing (ADR 0068).
        if self.tasks_previews(key, pane_id) {
            return;
        }
        let pending_key = (key, pane_id);
        if self
            .pending_sizes
            .get(&pending_key)
            .is_some_and(|pending| pending.size == size && pending.stands(active))
            || self
                .terminal(key, pane_id)
                .is_some_and(|terminal| terminal.view.size == size)
        {
            return;
        }
        if self.terminal_command(key, pane_id, TerminalCommand::Resize(size)) {
            self.pending_sizes
                .insert(pending_key, PendingSize::new(size));
            cx.notify();
        }
    }

    /// Repaints the Panels whose sent size has gone a heartbeat without a frame carrying
    /// it, so they measure and send it again while this window is the active one.
    pub(super) fn retry_dropped_sizes(&mut self, cx: &mut Context<Self>) {
        // Any of this Client's windows counts as the active one (ADR 0043).
        if !cx
            .active_window()
            .is_some_and(|active| self.windows.iter().any(|view| view.handle == active))
        {
            return;
        }
        let dropped: Vec<_> = self
            .pending_sizes
            .iter()
            .filter(|&(&(key, pane_id), pending)| {
                !pending.stands(true)
                    && self
                        .terminal(key, pane_id)
                        .is_some_and(|terminal| terminal.view.size != pending.size)
            })
            .filter_map(|(pane, _)| self.panels.get(pane).cloned())
            .collect();
        for panel in dropped {
            panel.update(cx, |_, cx| cx.notify());
        }
    }

    /// A click or a key in this window's focused Pane takes the sizing back while a size
    /// it sent that Server still waits on a frame (ADR 0041): another Client sized the
    /// terminals, and the person is using this window now.
    pub(super) fn reclaim_terminal_sizing(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) {
        if self.terminal_input.reported_focus != Some((key, pane_id)) {
            return;
        }
        let dropped = self
            .pending_sizes
            .iter()
            .any(|(&(pending_key, pane), pending)| {
                pending_key == key
                    && self
                        .terminal(key, pane)
                        .is_some_and(|terminal| terminal.view.size != pending.size)
            });
        if dropped && self.terminal_command(key, pane_id, TerminalCommand::Focus(true)) {
            self.measure_terminals_again(key, cx);
        }
    }

    /// Reporting focus makes this window the one that sizes the Server's terminals (ADR
    /// 0036). Sizes it sent while another Client held that were dropped, so every Panel
    /// of that Server measures again and sends what differs.
    fn measure_terminals_again(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        self.pending_sizes
            .retain(|(pending_key, _), _| *pending_key != key);
        for ((panel_key, _), panel) in &self.panels {
            if *panel_key == key {
                panel.update(cx, |_, cx| cx.notify());
            }
        }
    }

    pub(crate) fn update_terminal_geometry(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        bounds: Bounds<Pixels>,
        cell_size: Size<Pixels>,
        window: &Window,
    ) {
        let geometry = TerminalGeometry { bounds, cell_size };
        let changed = self.terminal_geometry.get(&(key, pane_id)) != Some(&geometry);
        self.terminal_geometry.insert((key, pane_id), geometry);
        if changed
            && self
                .terminal_input
                .composition
                .as_ref()
                .is_some_and(|composition| {
                    composition.belongs_to_target(self.terminal_input.target)
                        && composition.belongs_to(key, pane_id)
                })
        {
            window.invalidate_character_coordinates();
        }
    }

    pub(crate) fn terminal_layout_is_current(
        &self,
        key: ConnectionKey,
        pane_id: PaneId,
        bounds: Bounds<Pixels>,
        cell_size: Size<Pixels>,
        terminal_size: TerminalSize,
        active: bool,
    ) -> bool {
        self.terminal_geometry.get(&(key, pane_id)) == Some(&TerminalGeometry { bounds, cell_size })
            && (self
                .pending_sizes
                .get(&(key, pane_id))
                .is_some_and(|pending| pending.size == terminal_size && pending.stands(active))
                || self
                    .terminal(key, pane_id)
                    .is_some_and(|terminal| terminal.view.size == terminal_size))
    }

    /// A window that loses activation mid-gesture never sees the button released.
    /// Only the transition ends the gesture: focus syncs also run on every Server event,
    /// and a click into an inactive window arrives before its activation does.
    pub(super) fn end_pointer_gesture_on_deactivation(&mut self, window: &mut Window) {
        if window.is_window_active() {
            return;
        }
        window.release_pointer();
        self.terminal_input.mouse_capture = None;
        if let Some(selection) = &mut self.terminal_input.selection {
            selection.dragging = false;
        }
    }

    pub(crate) fn sync_terminal_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The focus this Client reports is the window last activated's (ADR 0043); a
        // window in the background has none to report and must not clear it.
        if window.window_handle() != self.last_active {
            return;
        }
        let focused = window
            .is_window_active()
            .then(|| {
                self.panels
                    .iter()
                    .find_map(|(&(key, pane_id), panel)| {
                        panel
                            .read(cx)
                            .focus_handle
                            .is_focused(window)
                            .then_some((key, pane_id))
                    })
                    .or_else(|| self.focused_chat(window, cx))
            })
            .flatten();
        self.look_at_chat(focused);
        if self.terminal_input.set_focused(focused)
            && let Some((key, pane_id)) = focused
        {
            // Returning to the window shows this Pane: its completion has been seen.
            self.mark_pane_seen(key, pane_id);
            cx.dismiss_system_notification(&notifications::pane_notification_tag(key, pane_id))
                .detach();
            self.clear_pane_attention(key, pane_id);
            cx.notify();
        }
        let reportable_focus = focused.filter(|(key, _)| {
            self.connection(*key)
                .is_some_and(|connection| connection.status == ConnectionStatus::Connected)
        });
        // A Chat has no terminal to report it to.
        let reportable_focus = reportable_focus.filter(|slot| self.panels.contains_key(slot));
        if reportable_focus == self.terminal_input.reported_focus {
            return;
        }
        self.terminal_input.mouse_motion = None;

        if let Some((key, pane_id)) = self.terminal_input.reported_focus.take() {
            self.terminal_command(key, pane_id, TerminalCommand::Focus(false));
        }
        if let Some((key, pane_id)) = reportable_focus
            && self.terminal_command(key, pane_id, TerminalCommand::Focus(true))
        {
            self.terminal_input.reported_focus = Some((key, pane_id));
            self.measure_terminals_again(key, cx);
        }
    }

    pub(super) fn action_terminal_tab(
        &mut self,
        _: &TerminalTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_terminal_action_key(
            "tab",
            TerminalKey::Tab,
            TerminalModifiers::default(),
            window,
            cx,
        );
    }

    pub(super) fn action_terminal_back_tab(
        &mut self,
        _: &TerminalBackTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_terminal_action_key(
            "tab",
            TerminalKey::BackTab,
            TerminalModifiers {
                shift: true,
                ..TerminalModifiers::default()
            },
            window,
            cx,
        );
    }

    fn send_terminal_action_key(
        &mut self,
        stroke_key: &str,
        terminal_key: TerminalKey,
        modifiers: TerminalModifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((key, pane_id)) = self.terminal_input.target else {
            cx.propagate();
            return;
        };
        if !self.terminal_is_focused(key, pane_id, window, cx) {
            cx.propagate();
            return;
        }

        self.clear_selection(cx);
        self.reclaim_terminal_sizing(key, pane_id, cx);
        self.forward_key(
            key,
            pane_id,
            stroke_key,
            terminal_key,
            modifiers,
            TerminalKeyEventKind::Press,
        );
    }

    /// Sends a key the user pressed or holds to a Pane's program and remembers it, so
    /// that its release follows; a key Condr keeps for itself never gets one.
    pub(super) fn forward_key(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        stroke_key: &str,
        terminal_key: TerminalKey,
        modifiers: TerminalModifiers,
        kind: TerminalKeyEventKind,
    ) {
        let command = TerminalCommand::Key {
            key: terminal_key.clone(),
            modifiers,
            kind,
        };
        if self.terminal_command(key, pane_id, command) {
            self.terminal_input
                .forwarded_keys
                .insert(stroke_key.to_owned(), (key, pane_id, terminal_key));
        }
    }

    fn terminal_is_focused(
        &self,
        key: ConnectionKey,
        pane_id: PaneId,
        window: &Window,
        cx: &App,
    ) -> bool {
        self.panels
            .get(&(key, pane_id))
            .map(|panel| panel.read(cx).focus_handle.clone())
            .is_some_and(|focus| focus.is_focused(window))
    }

    pub(super) fn key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((key, pane_id)) = self.terminal_input.target else {
            return;
        };
        let stroke = &event.keystroke;
        if should_defer_to_character_input(event) || window.has_active_dialog(cx) {
            return;
        }
        if let Some(action) = self.keymap.action_for(stroke) {
            window.dispatch_action(action, cx);
            cx.stop_propagation();
            return;
        }
        if !self.terminal_is_focused(key, pane_id, window, cx) {
            return;
        }
        let modifiers = stroke.modifiers;
        let has_selection = self
            .selection_for(key, pane_id)
            .and_then(|selection| {
                let columns = self.terminal(key, pane_id)?.view.size.columns;
                selection.selected_cell_range(columns)
            })
            .is_some();
        if is_image_paste_gesture(stroke)
            && self
                .connection(key)
                .is_some_and(|connection| connection.endpoint.as_local_path().is_none())
            && self.paste_clipboard_image(key, pane_id, cx)
        {
            cx.stop_propagation();
            return;
        }
        if let Some(shortcut) = terminal_clipboard_shortcut(stroke, has_selection) {
            match shortcut {
                TerminalClipboardShortcut::Copy if modifiers.platform => {
                    self.copy_terminal_selection_or_forward_cmd_c(key, pane_id, cx);
                }
                TerminalClipboardShortcut::Copy => {
                    self.copy_terminal_selection(key, pane_id, cx);
                }
                TerminalClipboardShortcut::Paste => {
                    self.paste_into_terminal(key, pane_id, cx);
                }
            }
            cx.stop_propagation();
            return;
        }
        // Cmd+Up and Cmd+Down go to the Server, which jumps between shell prompts while the
        // shell waits at one and otherwise passes them on as any key (ADR 0055).
        let prompt_jump = matches!(stroke.key.as_str(), "up" | "down")
            && modifiers
                == Modifiers {
                    platform: true,
                    ..Modifiers::default()
                };
        if modifiers.platform && !prompt_jump {
            // Cmd/Win chords without a binding are never terminal input (legacy encoding
            // has no way to carry the modifier, so Cmd+Ctrl+C must not become ETX).
            return;
        }
        if modifiers.alt && stroke.key == "f4" {
            // Windows closes the window on Alt+F4 only if no element handled the key;
            // GPUI hands it to the app first. No terminal program needs it.
            return;
        }
        let key_code = terminal_key_for(stroke, self.option_as_meta.applies(modifiers));
        if let Some(key_code) = key_code {
            self.clear_selection(cx);
            self.restart_cursor_blink(key, pane_id, cx);
            self.reclaim_terminal_sizing(key, pane_id, cx);
            self.forward_key(
                key,
                pane_id,
                &stroke.key,
                key_code,
                terminal_modifiers(modifiers),
                if event.is_held {
                    TerminalKeyEventKind::Repeat
                } else {
                    TerminalKeyEventKind::Press
                },
            );
            if !leaves_key_to_macos_input_method(stroke) {
                cx.stop_propagation();
            }
        }
    }

    /// A release goes only where its press went, with the modifiers held now (Shift may
    /// already be up). A chord whose modifier went first still releases the key pressed.
    pub(super) fn key_up(
        &mut self,
        event: &KeyUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        let Some((key, pane_id, pressed)) = self.terminal_input.forwarded_keys.remove(&stroke.key)
        else {
            return;
        };
        if self.terminal_input.target != Some((key, pane_id))
            || !self.terminal_is_focused(key, pane_id, window, cx)
        {
            return;
        }
        self.terminal_command(
            key,
            pane_id,
            TerminalCommand::Key {
                key: terminal_key_for(stroke, self.option_as_meta.applies(stroke.modifiers))
                    .unwrap_or(pressed),
                modifiers: terminal_modifiers(stroke.modifiers),
                kind: TerminalKeyEventKind::Release,
            },
        );
        cx.stop_propagation();
    }
}

fn terminal_modifiers(modifiers: Modifiers) -> TerminalModifiers {
    TerminalModifiers {
        shift: modifiers.shift,
        alt: modifiers.alt,
        control: modifiers.control,
        platform: modifiers.platform,
    }
}

/// Which Option keys type Meta, Esc and the key, rather than the character macOS
/// composes (`[client.terminal] macos_option_as_meta`, ADR 0063). Elsewhere Alt always
/// is Meta.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum OptionAsMeta {
    #[default]
    Off,
    Left,
    Right,
    Both,
}

impl OptionAsMeta {
    pub(super) const ALL: [Self; 4] = [Self::Off, Self::Left, Self::Right, Self::Both];

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Left => "left",
            Self::Right => "right",
            Self::Both => "both",
        }
    }

    pub(super) fn label(self) -> Cow<'static, str> {
        match self {
            Self::Off => t!("shortcuts.option_as_meta.disabled"),
            Self::Left => t!("shortcuts.option_as_meta.left"),
            Self::Right => t!("shortcuts.option_as_meta.right"),
            Self::Both => t!("shortcuts.option_as_meta.both"),
        }
    }

    /// An unknown value types characters, as Off does.
    pub(super) fn from_str(value: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|option| option.as_str() == value)
            .unwrap_or_default()
    }

    /// Whether the Option held in `modifiers` types Meta.
    pub(super) fn applies(self, modifiers: Modifiers) -> bool {
        if !cfg!(target_os = "macos") || !modifiers.alt {
            return false;
        }
        match self {
            Self::Off => false,
            Self::Both => true,
            Self::Left => option_keys_held().0,
            Self::Right => option_keys_held().1,
        }
    }
}

/// Whether the left and the right Option key are down. GPUI's modifiers have one Alt, so
/// this asks the window server, whose flags still tell the two apart.
#[cfg(target_os = "macos")]
fn option_keys_held() -> (bool, bool) {
    use objc2_core_graphics::{CGEventSource, CGEventSourceStateID};
    let flags = CGEventSource::flags_state(CGEventSourceStateID::HIDSystemState).0;
    // NX_DEVICELALTKEYMASK and NX_DEVICERALTKEYMASK, from IOLLEvent.h.
    (flags & 0x20 != 0, flags & 0x40 != 0)
}

#[cfg(not(target_os = "macos"))]
fn option_keys_held() -> (bool, bool) {
    (false, false)
}

/// The terminal key a GPUI keystroke stands for, or `None` when it is plain text (which
/// arrives through the input handler) or not terminal input at all. `option_as_meta`
/// sends an Option chord as Meta and the key, not the text Option composes.
///
/// Platform notes: GPUI's `key` is the unshifted key name on every platform, `key_char` is
/// what typing would produce. macOS fills `key_char` for Option chords ("ß" for option-s),
/// so Option types characters like Terminal.app, iTerm2 and Zed do by default; Windows
/// leaves `key_char` empty while Alt is held, so a shifted letter is uppercased here.
pub(super) fn terminal_key_for(stroke: &Keystroke, option_as_meta: bool) -> Option<TerminalKey> {
    let modifiers = stroke.modifiers;
    let named = match stroke.key.as_str() {
        "enter" => Some(TerminalKey::Enter),
        "tab" if modifiers.shift => Some(TerminalKey::BackTab),
        "tab" => Some(TerminalKey::Tab),
        "backspace" => Some(TerminalKey::Backspace),
        "delete" => Some(TerminalKey::Delete),
        "escape" => Some(TerminalKey::Escape),
        "up" => Some(TerminalKey::Up),
        "down" => Some(TerminalKey::Down),
        "right" => Some(TerminalKey::Right),
        "left" => Some(TerminalKey::Left),
        "home" => Some(TerminalKey::Home),
        "end" => Some(TerminalKey::End),
        "pageup" => Some(TerminalKey::PageUp),
        "pagedown" => Some(TerminalKey::PageDown),
        "insert" => Some(TerminalKey::Insert),
        key if key.len() > 1 && key.starts_with('f') => key[1..]
            .parse::<u8>()
            .ok()
            .filter(|number| (1..=20).contains(number))
            .map(TerminalKey::Function),
        _ => None,
    };
    if named.is_some() || !(modifiers.control || modifiers.alt) {
        return named;
    }
    let printable = stroke
        .key_char
        .as_deref()
        .filter(|_| !option_as_meta)
        .filter(|text| !text.is_empty() && text.chars().all(|ch| !ch.is_control()));
    if cfg!(target_os = "macos") && !modifiers.control && printable.is_some() {
        // Option produced text (ß, €, [ on non-US layouts, or a composed sequence): let
        // it be typed.
        return None;
    }
    let key_char = printable.filter(|text| text.chars().count() == 1);
    let text = match key_char {
        Some(text) => text.to_owned(),
        None => match stroke.key.as_str() {
            "space" => " ".to_owned(),
            key if key.chars().count() == 1 => {
                if modifiers.shift {
                    key.to_ascii_uppercase()
                } else {
                    key.to_owned()
                }
            }
            // capslock, pause, printscreen…: nothing a terminal can encode.
            _ => return None,
        },
    };
    Some(TerminalKey::Character(text))
}

/// Whether a key already sent to the terminal still goes on, unhandled, to the macOS
/// input method. GPUI hands Enter to Condr before the input method, so an input method
/// that switches Chinese/English on a lone Shift tap saw a quick Shift+Enter as one
/// (zed#21042). Unhandled, it reaches the input method, which turns it into
/// `insertNewline:`, a command GPUI drops, so the terminal still gets one LF.
fn leaves_key_to_macos_input_method(stroke: &Keystroke) -> bool {
    cfg!(target_os = "macos") && stroke.key == "enter" && stroke.modifiers == Modifiers::shift()
}

pub(super) fn should_defer_to_character_input(event: &KeyDownEvent) -> bool {
    event.prefer_character_input
        && event
            .keystroke
            .key_char
            .as_deref()
            .is_some_and(|text| !text.is_empty() && text.chars().all(|ch| !ch.is_control()))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TerminalClipboardShortcut {
    Copy,
    Paste,
}

pub(super) fn terminal_clipboard_shortcut(
    stroke: &Keystroke,
    has_selection: bool,
) -> Option<TerminalClipboardShortcut> {
    let modifiers = stroke.modifiers;
    if modifiers.alt || modifiers.function {
        return None;
    }

    let command_only =
        cfg!(target_os = "macos") && modifiers.platform && !modifiers.control && !modifiers.shift;
    let control_only = modifiers.control && !modifiers.platform && !modifiers.shift;
    // Ctrl+Shift+C/V is the Linux/Windows terminal convention; macOS has Cmd and keeps
    // every Ctrl chord for the PTY, as Zed and herdr do.
    let control_shift =
        !cfg!(target_os = "macos") && modifiers.control && !modifiers.platform && modifiers.shift;
    let shift_only = modifiers.shift && !modifiers.control && !modifiers.platform;

    match stroke.key.as_str() {
        "c" if command_only
            || control_shift
            || (cfg!(windows) && control_only && has_selection) =>
        {
            Some(TerminalClipboardShortcut::Copy)
        }
        "v" if command_only || control_shift || (cfg!(windows) && control_only) => {
            Some(TerminalClipboardShortcut::Paste)
        }
        "insert" if control_only => Some(TerminalClipboardShortcut::Copy),
        "insert" if shift_only => Some(TerminalClipboardShortcut::Paste),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct TerminalGeometry {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) cell_size: Size<Pixels>,
}
