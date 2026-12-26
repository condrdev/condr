//! A terminal Pane as a GPUI Dock panel.

use super::handover::{handover_button, handover_item};
use super::*;
use crate::terminal_element::TerminalScrollbar;
use condr_core::{TerminalProgress, TerminalProgressState, TerminalScroll};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use rust_i18n::t;

mod find_bar;

pub(super) struct TerminalPanel {
    connection_key: ConnectionKey,
    pane_id: PaneId,
    owner: WeakEntity<Condr>,
    /// Most of what the Panel shows lives on `Condr`, which notifies when it changes.
    _owner_changed: Option<Subscription>,
    pub(super) focus_handle: FocusHandle,
    pub(super) render_cache: Rc<RefCell<TerminalRenderCache>>,
    pub(super) scroll_remainder: Rc<RefCell<Point<f32>>>,
    scrollbar: TerminalScrollbar,
    /// The pointer is over the strip at the Pane's right edge the scrollbar takes.
    scrollbar_edge_hovered: bool,
    find: Option<find_bar::FindBar>,
    /// The header's split and zoom buttons stepped aside to leave the title its room.
    header_buttons_hidden: bool,
    /// What the buttons took from the title when they last showed.
    header_buttons_width: Pixels,
    /// Focus listeners belong to a window; a Panel moved to another window (ADR 0043)
    /// listens again there.
    focus_subscriptions: Option<(AnyWindowHandle, [Subscription; 2])>,
    ime_terminal_revision: Option<u64>,
    cursor_blink_hidden: bool,
    /// Runs only while the focused cursor asks to blink; dropping it stops the blink.
    _cursor_blink: Option<Task<()>>,
    /// How many times the Panel rendered, for the tests that it renders only when what it
    /// shows changed.
    #[cfg(all(test, feature = "test-support"))]
    pub(super) renders: usize,
}

/// The gap between the Pane's border and its grid, painted as the terminal's background.
const TERMINAL_INSET: Pixels = px(5.);

/// The header's buttons give way when keeping them leaves the title less than its whole
/// width and less than this.
const TITLE_ROOM: Rems = rems(8.);

/// Half a blink period, matching the common host-terminal cadence.
const CURSOR_BLINK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);

impl TerminalPanel {
    pub(super) fn new(
        connection_key: ConnectionKey,
        pane_id: PaneId,
        owner: WeakEntity<Condr>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            connection_key,
            pane_id,
            _owner_changed: owner
                .upgrade()
                .map(|owner| cx.observe(&owner, |_, _, cx| cx.notify())),
            owner,
            focus_handle: cx.focus_handle(),
            render_cache: Rc::new(RefCell::new(TerminalRenderCache::default())),
            scroll_remainder: Rc::new(RefCell::new(point(0., 0.))),
            scrollbar: TerminalScrollbar::new(TERMINAL_INSET),
            scrollbar_edge_hovered: false,
            find: None,
            header_buttons_hidden: false,
            header_buttons_width: px(0.),
            focus_subscriptions: None,
            ime_terminal_revision: None,
            cursor_blink_hidden: false,
            _cursor_blink: None,
            #[cfg(all(test, feature = "test-support"))]
            renders: 0,
        }
    }

    /// Whether the cursor blinks, for the test that an inactive window's stands still.
    #[cfg(all(test, feature = "test-support"))]
    pub(super) fn cursor_blinks(&self) -> bool {
        self._cursor_blink.is_some()
    }

    /// Shows the cursor and restarts the phase, so input never lands on a hidden cursor.
    fn restart_cursor_blink(&mut self, cx: &mut Context<Self>) {
        self.cursor_blink_hidden = false;
        self._cursor_blink = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(CURSOR_BLINK_INTERVAL).await;
                let toggled = this.update(cx, |this, cx| {
                    this.cursor_blink_hidden = !this.cursor_blink_hidden;
                    cx.notify();
                });
                if toggled.is_err() {
                    break;
                }
            }
        }));
    }
}

impl EventEmitter<PanelEvent> for TerminalPanel {}

impl Focusable for TerminalPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for TerminalPanel {
    fn panel_name(&self) -> &'static str {
        "CondrTerminal"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }
}

impl Render for TerminalPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(test, feature = "test-support"))]
        {
            self.renders += 1;
        }
        let handle = window.window_handle();
        if self
            .focus_subscriptions
            .as_ref()
            .is_none_or(|(subscribed, _)| *subscribed != handle)
        {
            let focus_owner = self.owner.clone();
            let blur_owner = self.owner.clone();
            // GPUI leases this Panel while it runs a focus callback, and sync_terminal_focus
            // reads every Panel, so the owner update has to wait for the lease to be released.
            self.focus_subscriptions = Some((
                handle,
                [
                    cx.on_focus(&self.focus_handle, window, move |_, window, cx| {
                        let owner = focus_owner.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = owner.update(cx, |app, cx| app.sync_terminal_focus(window, cx));
                        });
                    }),
                    cx.on_blur(&self.focus_handle, window, move |_, window, cx| {
                        let owner = blur_owner.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = owner.update(cx, |app, cx| app.sync_terminal_focus(window, cx));
                        });
                    }),
                ],
            ));
        }
        let owner = self.owner.upgrade();
        // Tasks mode's area shows one Pane whose layout and Tab actions do nothing there
        // (ADR 0068), so its header offers none of them.
        let in_tasks_mode = owner.as_ref().is_some_and(|owner| {
            let app = owner.read(cx);
            app.in_tasks_mode(app.window_view(window))
        });
        let (
            terminal,
            active,
            solo,
            can_mutate,
            marked_text,
            selection,
            hovered_link,
            runtime_epoch,
            pane_title,
            agent_kind,
            agent_status,
            attention,
            zoomed,
            pasting,
            progress,
        ) = owner
            .as_ref()
            .map(|owner| {
                let app = owner.read(cx);
                let active = app.terminal_input.target == Some((self.connection_key, self.pane_id));
                let connection = app.connection(self.connection_key);
                let zoomed = connection.is_some_and(|connection| {
                    connection.model.zoomed_panes().contains(&self.pane_id)
                });
                // A zoomed Pane is alone on its surface too, but it is not the Tab's only
                // Pane: keeping the active border is what says "zoomed".
                let solo = !zoomed
                    && app.dock_surfaces.iter().any(|(surface_key, surface)| {
                        surface_key.connection_key == self.connection_key
                            && surface.pane_ids.len() == 1
                            && surface.pane_ids.contains(&self.pane_id)
                    });
                let terminal = app.terminal(self.connection_key, self.pane_id).cloned();
                let pane_title = connection
                    .and_then(|connection| connection.pane_title(self.pane_id))
                    .map(SharedString::from)
                    .unwrap_or_else(|| t!("terminal.title").into());
                (
                    terminal,
                    active,
                    solo,
                    connection.is_some_and(ServerConnection::can_mutate),
                    app.marked_text_for(self.connection_key, self.pane_id),
                    app.selection_for(self.connection_key, self.pane_id),
                    app.hovered_link_for(self.connection_key, self.pane_id),
                    connection.and_then(|connection| connection.model.runtime_epoch()),
                    pane_title,
                    connection
                        .and_then(|connection| connection.model.agents().get(&self.pane_id))
                        .map(|agent| agent.kind),
                    connection
                        .and_then(|connection| connection.model.agent_display_state(self.pane_id))
                        .map(super::left_sidebar::agent_sidebar_status),
                    connection.is_some_and(|connection| {
                        connection.model.attention().contains(&self.pane_id)
                    }),
                    zoomed,
                    connection.is_some_and(|connection| {
                        connection.pasting_images.contains(&self.pane_id)
                    }),
                    connection.and_then(|connection| {
                        connection
                            .model
                            .terminal_progress()
                            .get(&self.pane_id)
                            .copied()
                    }),
                )
            })
            .unwrap_or((
                None,
                false,
                false,
                false,
                None,
                None,
                None,
                None,
                t!("terminal.title").into(),
                None,
                None,
                false,
                false,
                false,
                None,
            ));
        let ime_terminal_revision = marked_text
            .as_ref()
            .and_then(|_| terminal.as_ref().map(|terminal| terminal.view.revision));
        if self.ime_terminal_revision.is_some()
            && ime_terminal_revision.is_some()
            && self.ime_terminal_revision != ime_terminal_revision
        {
            window.invalidate_character_coordinates();
        }
        self.ime_terminal_revision = ime_terminal_revision;

        // Blink when the VT's cursor does, by default or as the program asked, and only
        // in the focused Pane of the active window; activation redraws every Panel.
        let blinking = terminal
            .as_ref()
            .and_then(|terminal| terminal.view.cursor)
            .is_some_and(|cursor| {
                cursor.blinking && cursor.shape != condr_core::TerminalCursorShape::Hidden
            })
            && crate::terminal_element::cursor_has_keyboard(&self.focus_handle, window, cx);
        if !blinking {
            self._cursor_blink = None;
            self.cursor_blink_hidden = false;
        } else if self._cursor_blink.is_none() {
            self.restart_cursor_blink(cx);
        }

        let key = self.connection_key;
        let pane_id = self.pane_id;
        // Kit's scrollbar asks this Panel to render after a drag or a click on its track.
        if let Some(row) = self.scrollbar.take_requested_row() {
            let owner = self.owner.clone();
            window.defer(cx, move |_, cx| {
                let _ = owner.update(cx, |app, _| {
                    let scroll = TerminalCommand::Scroll(TerminalScroll::Row(row));
                    app.terminal_command(key, pane_id, scroll)
                });
            });
        }
        let search = terminal
            .as_ref()
            .map(|terminal| terminal.view.search.clone())
            .unwrap_or_default();
        self.follow_search(&search.needle, window, cx);
        let find_bar = self.render_find_bar(&search, cx);
        // At the bottom, where a Pane nearly always is, there is no bar until the pointer
        // reaches the edge (ADR 0077). Not Kit's Hover mode: Kit shows its bar for a moment
        // whenever the offset changes or its state is new, which every line of output and
        // every Pane shown again would do there.
        let show_scrollbar = self.scrollbar_edge_hovered
            || self.scrollbar.dragging()
            || search.is_active()
            || terminal
                .as_ref()
                .is_some_and(|terminal| terminal.view.display_offset > 0);
        let link_tooltip = hovered_link
            .as_ref()
            .map(|link| SharedString::from(link.uri.as_str()));
        let focus = self.focus_handle.clone();
        let click_owner = self.owner.clone();
        let copy_owner = self.owner.clone();
        let paste_owner = self.owner.clone();
        let has_terminal = terminal.is_some();
        let body = div()
            .id(format!("terminal-pane-{key}-{}", pane_id.as_u64()))
            .debug_selector(move || format!("terminal-pane-{}", pane_id.as_u64()))
            .key_context("CondrTerminal")
            .track_focus(&self.focus_handle)
            // The macOS Edit menu's items, and Kit's Cmd+C and Cmd+V bindings, which
            // dispatch before `Condr::key_down` sees the keys. Elsewhere there is no
            // menu, and Kit binds Ctrl+C to Copy: answering it here would swallow the
            // key before the terminal could send ETX.
            .when(cfg!(target_os = "macos"), |body| {
                body.on_action(move |_: &gpui_kit::component::input::Copy, _, cx| {
                    let _ = copy_owner.update(cx, |app, cx| {
                        app.copy_terminal_selection_or_forward_cmd_c(key, pane_id, cx);
                    });
                })
                .on_action(move |_: &gpui_kit::component::input::Paste, _, cx| {
                    let _ =
                        paste_owner.update(cx, |app, cx| app.paste_into_terminal(key, pane_id, cx));
                })
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                let accepted = click_owner
                    .update(cx, |app, cx| app.press_pane(key, pane_id, window, cx))
                    .unwrap_or(false);
                if accepted {
                    focus.focus(window, cx);
                }
            })
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .overflow_hidden()
            .rounded_b(INNER_RADIUS)
            // The gap between border and grid belongs to the terminal, so it is
            // painted in the terminal's background rather than the pane chrome.
            .p(TERMINAL_INSET)
            .bg(cx
                .try_global::<TerminalPalette>()
                .cloned()
                .unwrap_or_default()
                .background)
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(cx.theme().mono_font_size)
            .line_height(relative(1.35))
            .child(if let (Some(owner), Some(terminal)) = (owner, terminal) {
                TerminalElement::new(
                    owner,
                    TerminalElementProps {
                        focus_handle: self.focus_handle.clone(),
                        connection_key: key,
                        pane_id,
                        terminal: terminal.view,
                        marked_text,
                        selection,
                        hovered_link,
                        runtime_epoch,
                        cursor_blink_hidden: self.cursor_blink_hidden,
                        render_cache: self.render_cache.clone(),
                        scroll_remainder: self.scroll_remainder.clone(),
                        scrollbar: self.scrollbar.clone(),
                    },
                )
                .into_any_element()
            } else {
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!("terminal.unavailable"))
                    .into_any_element()
            })
            .when(show_scrollbar, |body| {
                body.child(
                    div()
                        .debug_selector(move || format!("terminal-scrollbar-{}", pane_id.as_u64()))
                        .absolute()
                        .inset_0()
                        .child(Scrollbar::vertical(&self.scrollbar).mode(ScrollbarMode::Always)),
                )
            })
            .child(
                div()
                    .id("terminal-scrollbar-edge")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    // Kit's track.
                    .w(px(16.))
                    .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                        if this.scrollbar_edge_hovered != *hovered {
                            this.scrollbar_edge_hovered = *hovered;
                            cx.notify();
                        }
                    })),
            )
            .children(find_bar)
            .when_some(link_tooltip, |this, uri| {
                this.tooltip(move |window, cx| Tooltip::new(uri.clone()).build(window, cx))
            })
            .when_some(progress, |this, progress| {
                this.relative().child(
                    div()
                        .debug_selector(move || format!("terminal-progress-{}", pane_id.as_u64()))
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .child(progress_bar(key, pane_id, progress, cx)),
                )
            });

        let pane_menu = pane_menu(&self.owner, key, pane_id, can_mutate, PaneMenu::Terminal);
        let (offer, handover) = self
            .owner
            .read_with(cx, |app, cx| {
                (
                    app.handover_offer(key, pane_id, cx),
                    app.render_handover(key, pane_id, &self.owner, cx),
                )
            })
            .unwrap_or_default();
        let panel = cx.weak_entity();
        let header_buttons = (!self.header_buttons_hidden).then(|| {
            // Its own gap to the menu included, so hiding it frees just what it measures.
            h_flex()
                .relative()
                .items_center()
                .gap_1()
                .pr_1()
                .children(
                    offer
                        .as_ref()
                        .map(|offer| handover_button(&self.owner, key, pane_id, offer, can_mutate)),
                )
                .child(split_button(
                    &self.owner,
                    key,
                    pane_id,
                    SplitDirection::Horizontal,
                    can_mutate,
                ))
                .child(split_button(
                    &self.owner,
                    key,
                    pane_id,
                    SplitDirection::Vertical,
                    can_mutate,
                ))
                .child(zoom_button(&self.owner, key, pane_id, zoomed, can_mutate))
                .child({
                    let panel = panel.clone();
                    canvas(
                        move |bounds, _, cx| {
                            let _ = panel.update(cx, |panel, _| {
                                panel.header_buttons_width = bounds.size.width;
                            });
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .size_full()
                })
        });
        // The title's room, and the whole width it would take: the buttons step aside
        // only when they would leave it less than both, and come back a frame later.
        let title_room = {
            let title = pane_title.clone();
            canvas(
                move |bounds, window, cx| {
                    let style = window.text_style();
                    let rem = window.rem_size();
                    let whole = window
                        .text_system()
                        .shape_line(
                            title.clone(),
                            style.font_size.to_pixels(rem),
                            &[style.to_run(title.len())],
                            None,
                        )
                        .width;
                    let wanted = whole.min(TITLE_ROOM.to_pixels(rem));
                    let _ = panel.update(cx, |panel, cx| {
                        // A pixel of slack, so rounding never flips them back and forth.
                        let hidden = if panel.header_buttons_hidden {
                            bounds.size.width - panel.header_buttons_width < wanted + px(1.)
                        } else {
                            bounds.size.width < wanted
                        };
                        if hidden != panel.header_buttons_hidden {
                            panel.header_buttons_hidden = hidden;
                            cx.notify();
                        }
                    });
                },
                |_, (), _, _| {},
            )
            .absolute()
            .size_full()
        };
        // A Pane that ended has nothing left to type into (ADR 0096).
        let takes_drops = has_terminal
            && self.owner.upgrade().is_some_and(|owner| {
                owner
                    .read(cx)
                    .connection(key)
                    .is_some_and(|connection| !connection.model.exited().contains(&pane_id))
            });
        let title_tooltip = pane_title.clone();

        // A card in the Tab's gaps; the focused one of several is outlined in the accent.
        v_flex()
            .size_full()
            .overflow_hidden()
            .rounded(super::dock::PANE_RADIUS)
            .border_1()
            .border_color(if active && !solo {
                cx.theme().primary
            } else {
                cx.theme().border
            })
            .child(
                h_flex()
                    .id(format!("terminal-pane-header-{key}-{}", pane_id.as_u64()))
                    .debug_selector(move || format!("terminal-pane-header-{}", pane_id.as_u64()))
                    .h(px(28.))
                    .w_full()
                    .flex_shrink_0()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .rounded_t(INNER_RADIUS)
                    .occlude()
                    // The header has its own hitbox now that it can start a drag, so the
                    // tab group's focus-on-press no longer reaches through it. A click
                    // targets the Pane; a press that turns into a drag never counts as a
                    // click, so dragging a Pane away leaves the focus where it was.
                    .on_click({
                        let owner = self.owner.clone();
                        let focus = self.focus_handle.clone();
                        move |_, window, cx| {
                            let accepted = owner
                                .update(cx, |app, cx| app.press_pane(key, pane_id, window, cx))
                                .unwrap_or(false);
                            if accepted {
                                focus.focus(window, cx);
                            }
                        }
                    })
                    // Dragging the header rearranges the Tab (see `DraggedPane`). A zoomed
                    // Pane has nothing beside it to land on.
                    .when(can_mutate && !zoomed && !in_tasks_mode, |this| {
                        let name = pane_title.clone();
                        this.on_drag(
                            AnyDrag::new(super::dock::DraggedPane { key, pane_id }),
                            move |_, offset, _, cx| {
                                cx.stop_propagation();
                                let name = name.clone();
                                cx.new(|_| crate::widgets::drag_preview::DragPreview {
                                    icon: None,
                                    name,
                                    offset,
                                })
                            },
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            // The Agent's state leads the header, as it leads the Tab; the
                            // bell says it instead while it rings.
                            .when_some(agent_status.filter(|_| !attention), |header, status| {
                                header.children(super::left_sidebar::status_badge(status, cx).map(
                                    |badge| {
                                        div()
                                            .id(format!(
                                                "terminal-pane-status-{key}-{}",
                                                pane_id.as_u64()
                                            ))
                                            .debug_selector(move || {
                                                format!("terminal-pane-status-{}", pane_id.as_u64())
                                            })
                                            .size_4()
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .tooltip(move |window, cx| {
                                                Tooltip::new(status.label).build(window, cx)
                                            })
                                            .child(badge)
                                    },
                                ))
                            })
                            .when(attention, |header| {
                                header.child(
                                    div()
                                        .id(format!(
                                            "terminal-pane-bell-{key}-{}",
                                            pane_id.as_u64()
                                        ))
                                        .size_4()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .tooltip(|window, cx| {
                                            Tooltip::new(t!("terminal.bell").into_owned())
                                                .build(window, cx)
                                        })
                                        .child(
                                            super::left_sidebar::SidebarGlyph::Bell
                                                .icon()
                                                .xsmall()
                                                .text_color(cx.theme().warning),
                                        ),
                                )
                            })
                            // The agent's mark sits before its Pane title, so a row of
                            // Panes reads by agent before it reads by text.
                            .when_some(agent_kind, |this, kind| {
                                this.child(
                                    crate::widgets::icons::agent_mark(
                                        kind,
                                        cx.theme().muted_foreground,
                                    )
                                    .xsmall(),
                                )
                            })
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .relative()
                                    .text_xs()
                                    .child(
                                        div()
                                            .id(format!(
                                                "terminal-pane-title-{key}-{}",
                                                pane_id.as_u64()
                                            ))
                                            .truncate()
                                            .text_color(cx.theme().muted_foreground)
                                            .tooltip(move |window, cx| {
                                                Tooltip::new(title_tooltip.clone())
                                                    .build(window, cx)
                                            })
                                            .child(pane_title),
                                    )
                                    .child(title_room),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            // A remote image can take a while to cross the wire; without
                            // this the paste looks ignored until the path shows up.
                            .when(pasting, |this| {
                                this.child(
                                    h_flex()
                                        .id(format!(
                                            "terminal-pane-pasting-{key}-{}",
                                            pane_id.as_u64()
                                        ))
                                        .debug_selector(move || {
                                            format!("terminal-pane-pasting-{}", pane_id.as_u64())
                                        })
                                        .items_center()
                                        .gap_1()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(
                                            crate::widgets::spinner::spinner(
                                                cx.theme().muted_foreground,
                                            )
                                            .size_3(),
                                        )
                                        .child(t!("terminal.pasting_image")),
                                )
                            })
                            .when(!in_tasks_mode, |this| {
                                this.child(h_flex().children(header_buttons).child(pane_menu))
                            }),
                    ),
            )
            .child(body)
            .relative()
            .children(handover)
            .when(takes_drops, |this| {
                this.child(super::pane_drop::drop_target(
                    self.owner.clone(),
                    key,
                    pane_id,
                    self.focus_handle.clone(),
                ))
            })
    }
}
/// What the card's contents round their corners to, inside its one-pixel border.
pub(super) const INNER_RADIUS: Pixels = px(7.);

/// What a Pane header's menu begins with: Find for a terminal, nothing for a viewer, and
/// Expand All Steps for a Chat.
#[derive(Clone)]
pub(super) enum PaneMenu {
    Terminal,
    Viewer,
    Chat(WeakEntity<super::chat::ChatView>),
}

/// A Pane header's menu, a terminal's, a viewer's (ADR 0078) or a Chat's (ADR 0115).
pub(super) fn pane_menu(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    pane_id: PaneId,
    can_mutate: bool,
    kind: PaneMenu,
) -> impl IntoElement {
    let menu_owner = owner.clone();
    Button::new(format!("terminal-pane-menu-{key}-{}", pane_id.as_u64()))
        .icon(IconName::EllipsisVertical)
        .xsmall()
        .ghost()
        .tab_stop(false)
        .tooltip(t!("terminal.pane_menu.tooltip"))
        .accessibility_label(t!("terminal.pane_menu.tooltip"))
        .debug_selector(move || format!("terminal-pane-menu-{}", pane_id.as_u64()))
        .dropdown_menu(move |menu, window, cx| {
            let _ = menu_owner.update(cx, |app, cx| {
                app.set_target_pane(key, pane_id, cx);
            });
            let no_chat = menu_owner
                .update(cx, |app, _| {
                    app.ask_chat_agents(key);
                    app.no_chat_reason(key)
                })
                .ok()
                .flatten();
            let (chat_owner, move_owner) = (menu_owner.clone(), menu_owner.clone());
            let offer = menu_owner
                .read_with(cx, |app, cx| app.handover_offer(key, pane_id, cx))
                .ok()
                .flatten();
            let menu = match offer {
                Some(offer) => {
                    menu.item(handover_item(&menu_owner, key, pane_id, &offer, can_mutate))
                }
                None => menu,
            };
            let menu = match &kind {
                PaneMenu::Terminal => menu
                    .menu_with_enable(t!("terminal.pane_menu.find"), Box::new(Find), can_mutate)
                    .separator(),
                PaneMenu::Viewer => menu,
                PaneMenu::Chat(view) => {
                    let all = view
                        .read_with(cx, |view, _| view.all_expanded())
                        .unwrap_or_default();
                    let view = view.clone();
                    menu.item(
                        PopupMenuItem::new(t!("chat.expand_all"))
                            .checked(all)
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |view, cx| view.expand_all(!all, cx));
                            }),
                    )
                    .separator()
                }
            };
            menu.menu_with_enable(
                t!("terminal.pane_menu.split_right"),
                Box::new(SplitRight),
                can_mutate,
            )
            .menu_with_enable(
                t!("terminal.pane_menu.split_down"),
                Box::new(SplitDown),
                can_mutate,
            )
            .item(super::new_chat::open_beside_item(
                &chat_owner,
                key,
                pane_id,
                no_chat,
                can_mutate,
            ))
            .separator()
            .submenu(
                t!("terminal.pane_menu.swap"),
                window,
                cx,
                move |menu, _, _| {
                    menu.menu_with_enable(
                        t!("terminal.pane_menu.swap_left"),
                        Box::new(SwapLeft),
                        can_mutate,
                    )
                    .menu_with_enable(
                        t!("terminal.pane_menu.swap_right"),
                        Box::new(SwapRight),
                        can_mutate,
                    )
                    .menu_with_enable(
                        t!("terminal.pane_menu.swap_up"),
                        Box::new(SwapUp),
                        can_mutate,
                    )
                    .menu_with_enable(
                        t!("terminal.pane_menu.swap_down"),
                        Box::new(SwapDown),
                        can_mutate,
                    )
                },
            )
            // ADR 0078: out of its Tab, into one of its own.
            .item(
                PopupMenuItem::new(t!("terminal.pane_menu.move_to_new_tab"))
                    .disabled(!can_mutate)
                    .on_click(move |_, _, cx| {
                        let _ = move_owner.update(cx, |app, _| {
                            app.send_layout_to(key, LayoutCommand::MovePaneToNewTab { pane_id });
                        });
                    }),
            )
            .separator()
            .menu_with_enable(
                t!("terminal.pane_menu.toggle_zoom"),
                Box::new(ToggleZoom),
                can_mutate,
            )
            .menu_with_enable(
                t!("terminal.pane_menu.close_pane"),
                Box::new(ClosePane),
                can_mutate,
            )
        })
        .anchor(Anchor::TopRight)
}

/// A terminal Pane header's Split Right or Split Down.
pub(super) fn split_button(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    pane_id: PaneId,
    direction: SplitDirection,
    can_mutate: bool,
) -> Button {
    let (name, icon, label, action): (_, _, _, &dyn Action) = match direction {
        SplitDirection::Horizontal => (
            "split-right",
            Glyph::Columns2,
            t!("terminal.pane_menu.split_right"),
            &SplitRight,
        ),
        SplitDirection::Vertical => (
            "split-down",
            Glyph::Rows2,
            t!("terminal.pane_menu.split_down"),
            &SplitDown,
        ),
    };
    let owner = owner.clone();
    Button::new(format!("terminal-pane-{name}-{key}-{}", pane_id.as_u64()))
        .icon(Icon::new(icon))
        .xsmall()
        .ghost()
        .tab_stop(false)
        .tooltip_with_action(label.clone(), action, Some(SHORTCUT_CONTEXT))
        .accessibility_label(label)
        .debug_selector(move || format!("terminal-pane-{name}-{}", pane_id.as_u64()))
        .disabled(!can_mutate)
        .on_click(move |_, _, cx| {
            let _ = owner.update(cx, |app, cx| {
                app.set_target_pane(key, pane_id, cx);
                app.split(direction);
            });
        })
}

/// A terminal Pane header's zoom button. The zoom state is otherwise invisible: a zoomed Pane
/// looks like a one-Pane Tab.
pub(super) fn zoom_button(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    pane_id: PaneId,
    zoomed: bool,
    can_mutate: bool,
) -> Button {
    let zoom_owner = owner.clone();
    let zoom_label = if zoomed {
        t!("terminal.zoom_out")
    } else {
        t!("terminal.zoom_in")
    };
    Button::new(format!("terminal-pane-zoom-{key}-{}", pane_id.as_u64()))
        .icon(Icon::new(if zoomed {
            crate::widgets::icons::CondrIconName::Minimize2
        } else {
            crate::widgets::icons::CondrIconName::Maximize2
        }))
        .xsmall()
        .ghost()
        .tab_stop(false)
        .tooltip_with_action(zoom_label.clone(), &ToggleZoom, Some(SHORTCUT_CONTEXT))
        .accessibility_label(zoom_label)
        .debug_selector(move || format!("terminal-pane-zoom-{}", pane_id.as_u64()))
        .disabled(!can_mutate)
        .on_click(move |_, _, cx| {
            let _ = zoom_owner.update(cx, |app, cx| {
                app.set_target_pane(key, pane_id, cx);
                app.toggle_zoom();
            });
        })
}

/// A program's progress (OSC 9;4, or a percentage in its OSC 7501 status) as a thin bar
/// along the top of its terminal (ADR 0054), in the terminal colour scheme's own blue,
/// red for an error and yellow for a pause, so it reads on any scheme's background; it
/// sweeps when indeterminate.
fn progress_bar(
    key: ConnectionKey,
    pane_id: PaneId,
    progress: TerminalProgress,
    cx: &App,
) -> AnyElement {
    let palette = cx
        .try_global::<TerminalPalette>()
        .cloned()
        .unwrap_or_default();
    let (color, whole) = match progress.state {
        TerminalProgressState::Normal | TerminalProgressState::Indeterminate => {
            (palette.normal[4], false)
        }
        TerminalProgressState::Error => (palette.normal[1], true),
        TerminalProgressState::Paused => (palette.normal[3], true),
    };
    let id = SharedString::from(format!("terminal-progress-{key}-{}", pane_id.as_u64()));
    if progress.state == TerminalProgressState::Indeterminate {
        return indeterminate_bar(id, color, cx).into_any_element();
    }
    let fallback = if whole { 100.0 } else { 0.0 };
    Progress::new(id)
        .with_size(PROGRESS_HEIGHT)
        .color(color)
        .value(progress.percent.map_or(fallback, f32::from))
        .into_any_element()
}

/// The bar's height, a hairline.
const PROGRESS_HEIGHT: Pixels = px(2.);
/// How wide the sweep's sprite is drawn before it is stretched to the Pane: one small tile
/// whatever the width, where an SVG drawn at the Pane's would be rasterized per width and
/// cut at GPUI's 8192 device pixels on a wide Pane.
const SWEEP_TILE: Pixels = px(16.);
const SWEEP: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 2"><rect width="16" height="2"/></svg>"#;
/// One sweep, from a third of the bar in its middle out to its ends as it fades.
const SWEEP_PERIOD: std::time::Duration = std::time::Duration::from_millis(1500);

/// An indeterminate progress, as Kit's bar is with its track but sweeping otherwise: a
/// segment grows from the middle to both ends and fades, again and again. The window
/// stretches it in the scene it already drew (GPUI's timed transformation), so a program
/// reporting one for an hour renders its Pane no more than one that does not; Kit's
/// sweep renders it every frame. With motion reduced it stands still in the middle.
fn indeterminate_bar(id: SharedString, color: Hsla, cx: &App) -> impl IntoElement {
    let radius = if cx.theme().radius.is_zero() {
        px(0.)
    } else {
        PROGRESS_HEIGHT / 2.
    };
    gpui_kit::base::Progress::new(id)
        .indeterminate(true)
        .relative()
        .w_full()
        .h(PROGRESS_HEIGHT)
        .rounded(radius)
        .overflow_hidden()
        .child(div().absolute().size_full().bg(color.opacity(0.2)))
        .child(
            // The sweep scales a tile to the bar's width, which only its bounds know.
            canvas(
                move |bounds, window, cx| {
                    let full = bounds.size.width / SWEEP_TILE;
                    let mut sweep = svg()
                        .data(SWEEP)
                        .w(SWEEP_TILE)
                        .h(PROGRESS_HEIGHT)
                        .text_color(color)
                        .with_timed_transformation(
                            TimedTransformation::new(SWEEP_PERIOD)
                                .from(Transformation::scale(size(full / 3., 1.)))
                                .to(Transformation::scale(size(full, 1.)).with_alpha(0.))
                                .with_easing(Easing::EaseInOut)
                                .with_max_fps(30.),
                        )
                        .into_any_element();
                    let origin = point(bounds.center().x - SWEEP_TILE / 2., bounds.origin.y);
                    sweep.prepaint_as_root(
                        origin,
                        size(SWEEP_TILE, PROGRESS_HEIGHT).map(AvailableSpace::Definite),
                        window,
                        cx,
                    );
                    sweep
                },
                |_, mut sweep, window, cx| sweep.paint(window, cx),
            )
            .absolute()
            .size_full(),
        )
}

impl Condr {
    /// Input makes a blinking cursor visible again and restarts its phase.
    pub(super) fn restart_cursor_blink(&self, key: ConnectionKey, pane_id: PaneId, cx: &mut App) {
        if let Some(panel) = self.panels.get(&(key, pane_id)) {
            panel.update(cx, |panel, cx| {
                if panel._cursor_blink.is_some() {
                    panel.restart_cursor_blink(cx);
                    cx.notify();
                }
            });
        }
    }
}
