//! A Pane without a terminal as a GPUI Dock panel: the Diff, the Preview or Git Graph
//! (ADR 0078), a Chat (ADR 0115) or a group chat (ADR 0120) in a Pane's card, its header taking the Pane's click, drag
//! and menu as a terminal's does.

use super::dock::{DraggedPane, PANE_RADIUS};
use super::switch::switch_button;
use super::terminal_panel::{INNER_RADIUS, pane_menu, split_button, zoom_button};
use super::*;
use crate::widgets::icons::agent_mark;
use crate::widgets::viewer_header::pane_header_bar;
use condr_core::PaneContent;
use gpui_kit::component::diff::DiffState;
use rust_i18n::t;

pub(super) struct ViewerPanel {
    connection_key: ConnectionKey,
    pane_id: PaneId,
    owner: WeakEntity<Condr>,
    /// What the viewer shows lives on `Condr`, which notifies when it changes.
    _owner_changed: Option<Subscription>,
    /// A Diff's state is no view: its scrolling, folds and highlighting reach only those
    /// observing it.
    diff_changed: Option<(EntityId, Subscription)>,
    pub(super) focus_handle: FocusHandle,
}

impl ViewerPanel {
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
            diff_changed: None,
            focus_handle: cx.focus_handle(),
        }
    }

    fn observe_diff(&mut self, diff: Option<Entity<DiffState>>, cx: &mut Context<Self>) {
        if self.diff_changed.as_ref().map(|(id, _)| *id) != diff.as_ref().map(Entity::entity_id) {
            self.diff_changed =
                diff.map(|diff| (diff.entity_id(), cx.observe(&diff, |_, _, cx| cx.notify())));
        }
    }
}

impl EventEmitter<PanelEvent> for ViewerPanel {}

impl Focusable for ViewerPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl BasePanel for ViewerPanel {
    fn panel_name(&self) -> &'static str {
        "CondrViewer"
    }

    fn closable(&self, _: &App) -> bool {
        false
    }

    fn zoomable(&self, _: &App) -> bool {
        false
    }
}

impl Render for ViewerPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (key, pane_id) = (self.connection_key, self.pane_id);
        let chat = self.owner.read_with(cx, |app, cx| {
            let chat = app.chat_view(key, pane_id).map(|it| it.focus_handle(cx));
            chat.or_else(|| Some(app.group_view(key, pane_id)?.focus_handle(cx)))
        });
        let focus = chat
            .ok()
            .flatten()
            .unwrap_or_else(|| self.focus_handle.clone());
        // The viewers draw from Condr's state; a Dock panel renders after Condr has, so
        // Condr is free to update here.
        let rendered = self.owner.update(cx, |app, cx| {
            let card = app.render_viewer_pane(key, pane_id, &focus, window, cx);
            let diff = app.diff_pane.viewers.get(&(key, pane_id));
            (card, diff.map(|viewer| viewer.state.clone()))
        });
        let card = match rendered {
            Ok((card, diff)) => {
                self.observe_diff(diff, cx);
                card
            }
            Err(_) => div().into_any_element(),
        };
        div().size_full().track_focus(&focus).child(card)
    }
}

impl Condr {
    /// A viewer Pane's card: its header, with the Pane's controls after the viewer's own,
    /// above what it shows.
    fn render_viewer_pane(
        &self,
        key: ConnectionKey,
        pane_id: PaneId,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((connection, session)) = self
            .connection(key)
            .and_then(|connection| Some((connection, connection.session()?)))
        else {
            return div().into_any_element();
        };
        let (Some(workspace), Some(pane)) =
            (session.workspace_for_pane(pane_id), session.pane(pane_id))
        else {
            return div().into_any_element();
        };
        let workspace_id = workspace.id();
        let content = pane.content().clone();
        let can_mutate = connection.can_mutate();
        let zoomed = connection.model.zoomed_panes().contains(&pane_id);
        let active = self.terminal_input.target == Some((key, pane_id));
        // As a terminal's: a Pane alone in its Tab is not outlined (see `TerminalPanel`).
        let solo = !zoomed
            && self.dock_surfaces.iter().any(|(surface_key, surface)| {
                surface_key.connection_key == key
                    && surface.pane_ids.len() == 1
                    && surface.pane_ids.contains(&pane_id)
            });
        let muted = cx.theme().muted_foreground;
        let titled = |selector, icon: Icon, title: SharedString, cx: &App| {
            pane_header_bar(selector, cx)
                .child(icon.size_4().flex_shrink_0())
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_sm()
                        .font_medium()
                        .child(title),
                )
        };
        let (header, body, title): (Div, AnyElement, SharedString) = match &content {
            PaneContent::Viewer(Viewer::Diff { path }) => {
                let (header, body) = self.render_diff_pane(key, workspace_id, pane_id, path, cx);
                (header, body, path.to_string().into())
            }
            PaneContent::Viewer(Viewer::File { path }) => {
                let view = self.window_view(window);
                let (header, body) =
                    self.render_preview_pane(view, key, workspace_id, pane_id, path, cx);
                (header, body, path.to_string().into())
            }
            PaneContent::Viewer(Viewer::GitGraph) => {
                let title = SharedString::from(ViewerKind::GitGraph.name());
                (
                    titled(
                        "git-graph-header",
                        Icon::new(Glyph::GitGraph).text_color(muted),
                        title.clone(),
                        cx,
                    ),
                    self.render_git_graph(key, workspace_id, pane_id, cx),
                    title,
                )
            }
            PaneContent::Chat(chat) => {
                let title: SharedString = connection
                    .pane_title(pane_id)
                    .unwrap_or_else(|| chat.agent.label().to_owned())
                    .into();
                let view = self.chat_view(key, pane_id).cloned();
                (
                    titled(
                        "chat-header",
                        agent_mark(chat.agent, muted),
                        title.clone(),
                        cx,
                    ),
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        // It says itself when it changed (ADR 0115).
                        .children(view.map(|view| {
                            cached_unless_a11y(
                                view.into(),
                                StyleRefinement::default().size_full(),
                                window,
                            )
                        }))
                        .into_any_element(),
                    title,
                )
            }
            PaneContent::Group(group) => {
                let title: SharedString = connection
                    .pane_title(pane_id)
                    .unwrap_or_else(|| group.team.clone())
                    .into();
                let view = self.group_view(key, pane_id).cloned();
                let busy = view.as_ref().is_some_and(|view| view.read(cx).is_busy());
                let stop = (busy && can_mutate).then(|| {
                    Button::new("group-stop")
                        .debug_selector(|| "group-stop".into())
                        .flex_none()
                        .ghost()
                        .xsmall()
                        .icon(Glyph::Square)
                        .label(t!("group.stop_all"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.stop_group(key, pane_id);
                        }))
                });
                let mark = Icon::new(Glyph::UserRoundGroup).text_color(muted);
                (
                    titled("group-header", mark, title.clone(), cx).children(stop),
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        // As a Chat's.
                        .children(view.map(|view| {
                            cached_unless_a11y(
                                view.into(),
                                StyleRefinement::default().size_full(),
                                window,
                            )
                        }))
                        .into_any_element(),
                    title,
                )
            }
            PaneContent::Unsupported | PaneContent::Terminal { .. } => {
                let title = SharedString::from("?");
                (
                    titled(
                        "unsupported-pane-header",
                        Icon::new(Glyph::CircleAlert).text_color(muted),
                        title.clone(),
                        cx,
                    ),
                    self.render_unsupported_pane(key, cx),
                    title,
                )
            }
        };
        let owner = cx.weak_entity();
        // As a terminal's in Tasks mode's area (see `TerminalPanel`).
        let in_tasks_mode = self.in_tasks_mode(self.window_view(window));
        let switch_button = self
            .switch_offer(key, pane_id)
            .map(|offer| switch_button(&owner, key, pane_id, offer, can_mutate));
        let handover = self.render_handover(key, pane_id, &owner, cx);
        let is_group = self.group_view(key, pane_id).is_some();
        let is_live_chat = can_mutate && (self.chat_view(key, pane_id).is_some() || is_group);
        let menu = pane_menu(&owner, key, pane_id, can_mutate, false);
        let header = header
            .id(SharedString::from(format!(
                "viewer-pane-header-{key}-{}",
                pane_id.as_u64()
            )))
            .debug_selector(move || format!("viewer-pane-header-{}", pane_id.as_u64()))
            .rounded_t(INNER_RADIUS)
            .occlude()
            .on_click({
                let owner = owner.clone();
                let focus = focus.clone();
                move |_, window, cx| {
                    let accepted = owner
                        .update(cx, |app, cx| {
                            app.select_pane_as(key, pane_id, false, window, cx)
                        })
                        .unwrap_or(false);
                    if accepted {
                        focus.focus(window, cx);
                    }
                }
            })
            // Dragged onto another Pane, or onto the Tab strip (ADR 0078).
            .when(can_mutate && !zoomed && !in_tasks_mode, |this| {
                this.on_drag(
                    AnyDrag::new(DraggedPane { key, pane_id }),
                    move |_, offset, _, cx| {
                        cx.stop_propagation();
                        let name = title.clone();
                        cx.new(|_| crate::widgets::drag_preview::DragPreview {
                            icon: None,
                            name,
                            offset,
                        })
                    },
                )
            })
            .when(!in_tasks_mode, |this| {
                this.child(
                    h_flex()
                        .flex_none()
                        .gap_1()
                        .children(switch_button)
                        // A Chat is as much a Pane to work in as a terminal, and has its
                        // buttons.
                        .when(is_live_chat, |this| {
                            let split = |direction| {
                                split_button(&owner, key, pane_id, direction, can_mutate)
                            };
                            this.child(split(SplitDirection::Horizontal))
                                .child(split(SplitDirection::Vertical))
                                .child(zoom_button(&owner, key, pane_id, zoomed, can_mutate))
                        })
                        .child(menu),
                )
            });
        let theme = cx.theme();
        v_flex()
            .size_full()
            .overflow_hidden()
            .rounded(PANE_RADIUS)
            .border_1()
            .border_color(if active && !solo {
                theme.primary
            } else {
                theme.border
            })
            .bg(theme.background)
            // A press anywhere in it makes it the Pane the window's Pane actions act on.
            .capture_any_mouse_down({
                let owner = owner.clone();
                move |_, _, cx| {
                    let _ = owner.update(cx, |app, cx| app.set_target_pane(key, pane_id, cx));
                }
            })
            .child(header)
            .child(body)
            .relative()
            .children(handover)
            // A group chat knows whose message a file is dropped on.
            .when(is_live_chat && !is_group, |this| {
                this.child(super::pane_drop::drop_target(
                    owner,
                    key,
                    pane_id,
                    focus.clone(),
                ))
            })
            .into_any_element()
    }

    /// A Pane of a kind this build does not know (ADR 0078): what it needs.
    fn render_unsupported_pane(&self, key: ConnectionKey, cx: &mut Context<Self>) -> AnyElement {
        let server = self
            .connection(key)
            .and_then(|connection| connection.server_build.clone())
            .unwrap_or_default();
        v_flex()
            .debug_selector(|| "unsupported-pane".into())
            .flex_1()
            .min_h_0()
            .w_full()
            .items_center()
            .justify_center()
            .gap_1()
            .p_4()
            .child(div().text_sm().child(t!("unsupported_pane.title")))
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!(
                        "unsupported_pane.builds",
                        this = condr_core::build_identity(),
                        server = server
                    )),
            )
            .into_any_element()
    }
}
