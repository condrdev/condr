use super::back_forward::back_forward_buttons;
use super::left_sidebar::{DropTarget, attach_drop_target, drop_index};
use super::sidebar_motion::width_between;
use super::*;
use crate::widgets::drag_preview::DragPreview;
use crate::widgets::icons::CondrIconName;
use gpui_fps::fps_monitor;
use gpui_kit::component::InteractiveElementExt as _;
use gpui_kit::component::resizable::{HandleEdge, resize_handle};
use rust_i18n::t;

/// A Tab under drag, as an `AnyDrag`: the strip reorders it, and the Dock merges it into the
/// presented Tab at the edge its drop zones show (ADR 0078).
#[derive(Clone)]
pub(super) struct DraggedTab {
    pub(super) key: ConnectionKey,
    pub(super) workspace_id: WorkspaceId,
    pub(super) tab_id: TabId,
}

/// A Tab wider than this truncates its name; the tooltip keeps it.
const TAB_MAX_WIDTH: Rems = rems(16.);
/// No Tab is narrower than this, so a one-digit name is still a target.
const TAB_MIN_WIDTH: Rems = rems(6.);
/// The hairline between two idle Tabs: shorter than the Tab, as Chrome draws it.
const TAB_SEPARATOR_HEIGHT: Rems = rems(1.);
/// What sits over a Tab's trailing end: a chip in the Tab's own colour, with a short fade
/// before it, so a long name runs under it instead of colliding with it.
fn trailing_chip(chip: Hsla, radius: Pixels, child: impl IntoElement) -> Div {
    h_flex()
        .absolute()
        .right_0()
        .top_0()
        .bottom_0()
        .items_center()
        .child(div().w(px(14.)).h_full().bg(linear_gradient(
            90.,
            linear_color_stop(chip.opacity(0.), 0.),
            linear_color_stop(chip, 1.),
        )))
        .child(
            div()
                .h_full()
                .flex()
                .items_center()
                .pr_1()
                .bg(chip)
                .rounded_tr(radius)
                .rounded_br(radius)
                .child(child),
        )
}

pub(super) fn tab_label(tab_index: usize, name: &str) -> String {
    let number = tab_index + 1;
    if name.is_empty() {
        number.to_string()
    } else {
        format!("{number}  {name}")
    }
}

impl Condr {
    /// An unnamed Tab shows its focused Pane's title after its number, a viewer's kind
    /// (ADR 0078); `None` for a named Tab.
    pub(super) fn unnamed_tab_title(&self, key: ConnectionKey, tab: &Tab) -> Option<String> {
        let pane = tab
            .name()
            .is_empty()
            .then(|| tab.focused_pane())
            .flatten()?;
        match pane.viewer() {
            Some(viewer) => Some(viewer.kind().name().to_owned()),
            None => self.connection(key)?.pane_title(pane.id()),
        }
    }

    /// Moves `dragged` to the slot the insertion line shows in the strip of `key`'s
    /// Workspace `workspace_id`, whose Tabs are `tab_ids`.
    fn drop_tab(
        &mut self,
        dragged: &DraggedTab,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        tab_ids: &[TabId],
    ) {
        let Some(DropTarget::Tab { tab_id, after, .. }) = self.drop_target.take() else {
            return;
        };
        if dragged.key != key || dragged.workspace_id != workspace_id {
            return;
        }
        let place = |id| tab_ids.iter().position(|tab| *tab == id);
        let (Some(source), Some(target)) = (place(dragged.tab_id), place(tab_id)) else {
            return;
        };
        if let Some(index) = drop_index(source, target, after) {
            self.send_layout_to(
                key,
                LayoutCommand::MoveTab {
                    tab_id: dragged.tab_id,
                    target_index: index as u32,
                },
            );
        }
    }

    /// The active Workspace as two pieces: its Tab strip, which the title bar hosts so
    /// the Panes get the full body height, and the body under it. No strip without a
    /// Workspace.
    pub(super) fn render_workspace(
        &self,
        view: &WindowView,
        cx: &mut Context<Self>,
    ) -> WorkspaceChrome {
        // The main window's Tasks mode while Tasks is in its own window: the page saying
        // so, with the way there and back (ADR 0069).
        if view.page == ContentPage::Tasks
            && let Some(handle) = self
                .window_for(WindowScope::Tasks)
                .filter(|handle| *handle != view.handle)
        {
            return WorkspaceChrome {
                tab_strip: Some(self.render_tasks_title(false, cx)),
                actions: None,
                body: self.render_shown_elsewhere(WindowScope::Tasks, handle, cx),
            };
        }
        // The Experts page covers it as the Ports page does (ADR 0082).
        if view.page == ContentPage::Experts {
            return WorkspaceChrome {
                tab_strip: Some(self.render_experts_title(cx)),
                actions: None,
                body: self.render_experts_page(cx),
            };
        }
        // The Ports page covers the content area, the Tab strip included (ADR 0061).
        if let ContentPage::Ports(scope) = view.page {
            return WorkspaceChrome {
                tab_strip: Some(self.render_ports_title(cx)),
                actions: None,
                body: self.render_ports_page(view, scope, cx),
            };
        }
        let Some(connection) = self.connection(self.presented_key(view)) else {
            return WorkspaceChrome::body(div().size_full().into_any_element());
        };
        let can_mutate = connection.can_mutate() && !connection.pending_layouts.any();
        let Some(session) = connection.presented_session() else {
            return WorkspaceChrome::body(self.render_disconnected(connection, cx));
        };
        let key = connection.key;
        // A Device or Workspace another window draws leaves only its page here; a Tab
        // drawn elsewhere leaves its Workspace and Tab strip, with the page in its place.
        let elsewhere = self.shown_elsewhere(view);
        if let Some((scope @ (WindowScope::Device(_) | WindowScope::Workspace(..)), handle)) =
            elsewhere
        {
            return WorkspaceChrome::body(self.render_shown_elsewhere(scope, handle, cx));
        }
        let Some((_, _, workspace_id, active_tab)) = self.presented_in(view) else {
            // Nothing to show and not connected: say so, instead of a greyed-out Welcome.
            if connection.status != ConnectionStatus::Connected {
                return WorkspaceChrome::body(self.render_disconnected(connection, cx));
            }
            if !matches!(view.scope, WindowScope::Main | WindowScope::Device(_)) {
                // Its unit is gone; the window is closing.
                return WorkspaceChrome::body(div().size_full().into_any_element());
            }
            return WorkspaceChrome::body(self.render_welcome(key, can_mutate, cx));
        };
        let workspace = session
            .workspace(workspace_id)
            .expect("presented Workspace belongs to the restored Session");
        let surface_key = DockSurfaceKey {
            connection_key: key,
            tab_id: active_tab,
        };
        // Never a surface another window draws, even before this one rebuilds.
        let dock_area = (view.dock_surface == Some(surface_key) && elsewhere.is_none())
            .then(|| self.dock_surfaces.get(&surface_key))
            .flatten()
            .map(|surface| surface.area.clone());
        let page = elsewhere.map(|(scope, handle)| self.render_shown_elsewhere(scope, handle, cx));
        let strip = self.render_tab_strip(
            view,
            key,
            workspace_id,
            workspace,
            active_tab,
            can_mutate,
            cx,
        );
        // The veil covers the Panes rather than replacing them: the Dock keeps its
        // geometry, so a reconnect shows the live output in place.
        let body = div()
            .size_full()
            .relative()
            .when_some(dock_area, |view, dock_area| view.child(dock_area))
            .children(page)
            .children(self.render_reconnect_veil(connection, cx))
            .into_any_element();
        WorkspaceChrome {
            tab_strip: Some(strip),
            actions: {
                let run = self.render_run_widget(connection, workspace, cx);
                let open_in = self.render_open_in(connection, workspace, cx);
                (run.is_some() || open_in.is_some()).then(|| {
                    h_flex()
                        .flex_none()
                        .h_full()
                        .children(run)
                        .children(open_in)
                        .into_any_element()
                })
            },
            body,
        }
    }

    /// The Workspace's Tabs: a row that scrolls when it outgrows its slot, the way the
    /// Kit's `TabBar` scrolls its own, and brings a newly active Tab into view. "New Tab"
    /// follows the last Tab and scrolls with it. The Tabs themselves keep Condr's
    /// ghost-button look, which none of the Kit `Tab` variants draw.
    #[allow(clippy::too_many_arguments)]
    fn render_tab_strip(
        &self,
        view: &WindowView,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        workspace: &Workspace,
        active_tab: TabId,
        can_mutate: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let closes_workspace = workspace.tabs().len() == 1;
        // Drop handlers need the source index of the dragged Tab.
        let tab_ids = Rc::new(
            workspace
                .tabs()
                .iter()
                .map(|tab| tab.id())
                .collect::<Vec<_>>(),
        );
        let active_index = tab_ids.iter().position(|id| *id == active_tab);
        // A newly active Tab may sit past the row's edge; scroll it into view once. The
        // row's children alternate Tab and separator, so Tab `i` is child `2i`. For the
        // last Tab, scroll to "New Tab" right behind it, so a just-created Tab does not
        // leave the button it came from half hidden.
        let strip = &view.tab_strip_scroll;
        if view.last_scrolled_tab.replace(Some(active_tab)) != Some(active_tab)
            && let Some(index) = active_index
        {
            let item = if index + 1 == tab_ids.len() {
                2 * index + 1
            } else {
                2 * index
            };
            strip.scroll_to_item(item);
        } else {
            // A row that showed "New Tab" keeps showing it as its Tabs widen: a shell
            // titling a new Tab's Pane must not push the button back out. A row scrolled
            // away from it is left where it is.
            let new_tab = 2 * tab_ids.len().saturating_sub(1) + 1;
            let shown = strip.bounds_for_item(new_tab).is_some_and(|item| {
                item.right() + strip.offset().x <= strip.bounds().right() + px(1.)
            });
            if shown {
                strip.scroll_to_item(new_tab);
            }
        }
        let tab_count = tab_ids.len();
        let separator_color = cx.theme().border;
        let transparent = cx.theme().transparent;
        let muted = cx.theme().muted_foreground;
        let pane_titles = workspace
            .tabs()
            .iter()
            .map(|tab| self.unnamed_tab_title(key, tab))
            .collect::<Vec<_>>();
        // A Tab leads with the state of its Pane that most wants a person, as the sidebar
        // ranks them.
        let tab_statuses = workspace
            .tabs()
            .iter()
            .map(|tab| {
                let model = &self.connection(key)?.model;
                let statuses = tab
                    .panes()
                    .iter()
                    .filter_map(|pane| super::left_sidebar::pane_sidebar_status(model, pane.id()))
                    // Unknown says nothing, here as on the Pane; the sidebar counts it idle.
                    .filter(|status| status.key != "unknown");
                let (status, _) = *super::left_sidebar::agent_status_summary(statuses).first()?;
                let badge = super::left_sidebar::status_badge(status, cx)?;
                let tab_id = tab.id();
                Some(
                    div()
                        .debug_selector(move || format!("tab-status-{}", tab_id.as_u64()))
                        .flex_shrink_0()
                        .child(badge),
                )
            })
            .collect::<Vec<_>>();
        let mut tab_statuses = tab_statuses.into_iter();
        // Between two Tabs: the strip's gap, the separator, and the gap again.
        let tab_gap = rems(0.5).to_pixels(cx.theme().font_size) + px(1.);
        let tab_buttons = workspace.tabs().iter().enumerate().map(|(tab_index, tab)| {
            let tab_id = tab.id();
            let pane_title = pane_titles[tab_index].clone();
            // What the Tab shows, which its rename starts from.
            let tab_name = pane_title.clone().unwrap_or_else(|| tab.name().to_owned());
            let tab_status = tab_statuses.next().flatten();
            // The Pane that names the Tab is a Chat (ADR 0115).
            let chat = tab.focused_pane().and_then(|pane| pane.chat()).map(|_| {
                div()
                    .debug_selector(move || format!("tab-chat-{}", tab_id.as_u64()))
                    .flex_shrink_0()
                    .child(Icon::new(Glyph::MessageSquare).size_3p5().text_color(muted))
            });
            let tab_label = match &pane_title {
                Some(title) => format!("{}  {title}", tab_index + 1),
                None => tab_label(tab_index, &tab_name),
            };
            // The file of a Preview Pane in the Tab can be downloaded from its menu (ADR 0061).
            let preview_file = tab.panes().iter().find_map(|pane| match pane.viewer()? {
                Viewer::File { path } => Some(path.clone()),
                _ => None,
            });
            let activate_owner = cx.weak_entity();
            let menu_owner = cx.weak_entity();
            let target = DropTarget::Tab {
                key,
                tab_id,
                after: false,
            };
            let hover_group: SharedString = format!("tab-hover-{}", tab_id.as_u64()).into();
            let close_owner = cx.weak_entity();
            // The ghost Button's hovered (or, once selected, selected) background over the
            // title bar, made opaque, so the chip matches the Tab under the pointer.
            let tint = {
                let theme = cx.theme();
                if tab_id == active_tab {
                    theme.secondary_active
                } else if theme.mode.is_dark() {
                    theme.accent.opacity(0.5)
                } else {
                    theme.accent
                }
            };
            let close_chip = cx.theme().title_bar.blend(tint);
            let close_radius = cx.theme().radius;
            // A Preview Pane with unsaved text marks it where the close button appears, as
            // VS Code does, on the Tab's resting colour; hovering swaps in the close button.
            let unsaved = tab.panes().iter().any(|pane| {
                self.preview_pane
                    .editors
                    .get(&(key, pane.id()))
                    .is_some_and(|editor| editor.dirty)
            });
            let rest_chip = if tab_id == active_tab {
                close_chip
            } else {
                cx.theme().title_bar
            };
            // The ghost Button's label colour, enabled or not.
            let dot_color = if can_mutate {
                cx.theme().secondary_foreground
            } else {
                cx.theme().muted_foreground.opacity(0.5)
            };
            let tab_row = h_flex()
                .id(("tab-menu", tab_id.as_u64()))
                .flex_shrink_0()
                .relative()
                .group(hover_group.clone())
                // Inside the title bar a press would otherwise start a window move;
                // the Tab's own drag needs it.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .when(can_mutate, |this| {
                    let name: SharedString = tab_label.clone().into();
                    this.on_drag(
                        AnyDrag::new(DraggedTab {
                            key,
                            workspace_id,
                            tab_id,
                        }),
                        move |_, offset, _, cx| {
                            cx.stop_propagation();
                            let name = name.clone();
                            cx.new(|_| DragPreview {
                                icon: None,
                                name,
                                offset,
                            })
                        },
                    )
                });
            let move_owner = cx.weak_entity();
            let tab_row = if can_mutate {
                attach_drop_target::<AnyDrag, _>(
                    tab_row,
                    true,
                    tab_gap,
                    self.drop_indicator_for(target, cx),
                    move |half, cx| {
                        let _ = move_owner
                            .update(cx, |this, cx| this.set_drop_target(target, half, cx));
                    },
                    cx,
                )
            } else {
                tab_row
            };
            tab_row
                .child(
                    Button::new(("tab", tab_id.as_u64()))
                        .debug_selector(move || format!("tab-{}", tab_id.as_u64()))
                        .ghost()
                        .small()
                        .min_w(TAB_MIN_WIDTH)
                        .max_w(TAB_MAX_WIDTH)
                        .selected(tab_id == active_tab)
                        .child(
                            h_flex()
                                .min_w_0()
                                .gap_2()
                                .children(tab_status)
                                .children(chat)
                                .map(|row| match pane_title {
                                    Some(title) => row
                                        .child(
                                            div()
                                                .text_color(muted)
                                                .child(format!("{}", tab_index + 1)),
                                        )
                                        .child(div().min_w_0().truncate().child(title)),
                                    None => row
                                        .child(div().min_w_0().truncate().child(tab_label.clone())),
                                }),
                        )
                        .tooltip_with_action(
                            tab_label,
                            &ActivateTab { index: tab_index },
                            Some(SHORTCUT_CONTEXT),
                        )
                        .disabled(!can_mutate)
                        .on_click(move |_, window, cx| {
                            let _ = activate_owner.update(cx, |this, cx| {
                                this.activate_tab_on(key, tab_id, window, cx)
                            });
                        }),
                )
                .when(unsaved, |this| {
                    this.child(
                        trailing_chip(
                            rest_chip,
                            close_radius,
                            // The close button's own size, so the swap does not move.
                            div()
                                .debug_selector(move || format!("tab-unsaved-{}", tab_id.as_u64()))
                                .size_5()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(div().size(px(8.)).rounded_full().bg(dot_color)),
                        )
                        .group_hover(hover_group.clone(), |style| style.opacity(0.)),
                    )
                })
                // Hovering the Tab reveals a close button over its trailing end, as browser
                // tabs do.
                .child(
                    trailing_chip(
                        close_chip,
                        close_radius,
                        Button::new(("close-tab", tab_id.as_u64()))
                            .debug_selector(move || format!("close-tab-{}", tab_id.as_u64()))
                            .xsmall()
                            .ghost()
                            .icon(Icon::new(IconName::Close).size_3())
                            .tooltip(t!("workspace.tab.close"))
                            .disabled(!can_mutate)
                            // Neither a window move nor a Tab drag may start here.
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, window, cx| {
                                let _ = close_owner.update(cx, |this, cx| {
                                    this.close_tab_id(key, tab_id, closes_workspace, window, cx)
                                });
                            }),
                    )
                    .opacity(0.)
                    .group_hover(hover_group, |style| style.opacity(1.)),
                )
                .context_menu(move |menu, _, _| {
                    let rename_owner = menu_owner.clone();
                    let close_owner = menu_owner.clone();
                    let detach_owner = menu_owner.clone();
                    let rename_name = tab_name.clone();
                    menu.item(
                        PopupMenuItem::new(t!("workspace.tab.rename"))
                            .disabled(!can_mutate)
                            .on_click(move |_, window, cx| {
                                let name = rename_name.clone();
                                let _ = rename_owner.update(cx, |this, cx| {
                                    this.prompt_rename_tab_on(key, tab_id, name, window, cx)
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new(t!("workspace.tab.open_in_new_window")).on_click(
                            move |_, window, cx| {
                                let _ = detach_owner.update(cx, |this, cx| {
                                    this.open_in_new_window(
                                        WindowScope::Tab(key, tab_id),
                                        window,
                                        cx,
                                    )
                                });
                            },
                        ),
                    )
                    .when_some(preview_file.clone(), |menu, path| {
                        let download_owner = menu_owner.clone();
                        menu.item(PopupMenuItem::new(t!("workspace.tab.download")).on_click(
                            move |_, _, cx| {
                                let _ = download_owner.update(cx, |this, cx| {
                                    this.download_file(key, workspace_id, path.clone(), cx)
                                });
                            },
                        ))
                    })
                    .separator()
                    .item(
                        PopupMenuItem::new(t!("workspace.tab.close"))
                            .disabled(!can_mutate)
                            .on_click(move |_, window, cx| {
                                let _ = close_owner.update(cx, |this, cx| {
                                    this.close_tab_id(key, tab_id, closes_workspace, window, cx)
                                });
                            }),
                    )
                })
        });
        let new_tab_owner = cx.weak_entity();
        let new_tab_menu =
            super::new_chat::new_tab_menu(&new_tab_owner, key, workspace_id, can_mutate);
        h_flex()
            .debug_selector(|| "workspace-tabs".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                // The Kit TabBar's structure: a clipping row around the scrolling row, so
                // the wheel moves the Tabs and nothing after the row is pushed out.
                // Not `flex_1`: its `0%` basis is unresolvable while the title bar sizes
                // itself to its content, and Taffy then reports the whole row of Tabs
                // as this clip's width. An absolute zero basis reports nothing.
                h_flex()
                    .id("workspace-tabs-clip")
                    .flex_grow(1.)
                    .flex_shrink(1.)
                    .flex_basis(px(0.))
                    .min_w_0()
                    .h_full()
                    .overflow_x_hidden()
                    .child(
                        h_flex()
                            .id("workspace-tabs-scroll")
                            .h_full()
                            .gap_1()
                            .px_2()
                            .items_center()
                            .overflow_x_scroll()
                            .lock_scroll_axis()
                            .track_scroll(&view.tab_strip_scroll)
                            // Not the title bar's drag area: on Windows a press there is
                            // a caption press, which takes no mouse capture, so a Tab let
                            // go outside the window never arrived to open there (ADR 0043).
                            // The space after the Tabs still moves the window.
                            .occlude()
                            // A Tab let go anywhere over the strip, gaps included, lands
                            // where the insertion line shows; a Pane's header let go here
                            // leaves its Tab for one of its own (ADR 0078).
                            .when(can_mutate, |this| {
                                let drop_owner = cx.weak_entity();
                                this.on_drop(move |dragged: &AnyDrag, _, cx| {
                                    let _ = drop_owner.update(cx, |this, _| {
                                        let dragged = dragged.value();
                                        if let Some(tab) = dragged.downcast_ref::<DraggedTab>() {
                                            this.drop_tab(tab, key, workspace_id, &tab_ids);
                                        } else if let Some(pane) =
                                            dragged.downcast_ref::<super::dock::DraggedPane>()
                                            && pane.key == key
                                        {
                                            this.drop_target = None;
                                            this.send_layout_to(
                                                key,
                                                LayoutCommand::MovePaneToNewTab {
                                                    pane_id: pane.pane_id,
                                                },
                                            );
                                        }
                                    });
                                })
                            })
                            // Chrome's cue between two idle Tabs: a hairline in the gap.
                            // Beside the active Tab it is drawn transparent rather than
                            // left out, so the child indices `scroll_to_item` counts on
                            // hold, and the active Tab reads as one raised piece.
                            .children(tab_buttons.enumerate().flat_map(|(tab_index, row)| {
                                let separator = (tab_index + 1 < tab_count).then(|| {
                                    let beside_active = active_index.is_some_and(|active| {
                                        active == tab_index || active == tab_index + 1
                                    });
                                    div()
                                        .flex_none()
                                        .w(px(1.))
                                        .h(TAB_SEPARATOR_HEIGHT)
                                        .bg(if beside_active {
                                            transparent
                                        } else {
                                            separator_color
                                        })
                                        .into_any_element()
                                });
                                std::iter::once(row.into_any_element()).chain(separator)
                            }))
                            // One child, as `scroll_to_item` counts them.
                            .child(
                                h_flex()
                                    .flex_none()
                                    // Like the Tab rows: inside the title bar an unclaimed
                                    // press starts a window move on Windows, and the move
                                    // swallows the click.
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation()
                                    })
                                    .child(
                                        Button::new("new-tab")
                                            .debug_selector(|| "new-tab".into())
                                            .ghost()
                                            .small()
                                            .icon(IconName::Plus)
                                            .tooltip_with_action(
                                                t!("workspace.new_tab"),
                                                &NewTab,
                                                Some(SHORTCUT_CONTEXT),
                                            )
                                            .disabled(!can_mutate)
                                            .on_click(move |_, window, cx| {
                                                let _ = new_tab_owner.update(cx, |this, cx| {
                                                    this.new_tab_on(key, workspace_id, window, cx)
                                                });
                                            }),
                                    )
                                    .child(new_tab_menu),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// What `render_workspace` hands the window: the title bar's Tab strip, its actions, the
/// Run widget (ADR 0088) and "Open in", and the body under them.
pub(super) struct WorkspaceChrome {
    pub(super) tab_strip: Option<AnyElement>,
    pub(super) actions: Option<AnyElement>,
    pub(super) body: AnyElement,
}

impl WorkspaceChrome {
    fn body(body: AnyElement) -> Self {
        Self {
            tab_strip: None,
            actions: None,
            body,
        }
    }
}

/// The width of the welcome page's action column: wide enough for the longest row,
/// narrow enough that the labels stay one short reading column in a maximized window.
const WELCOME_COLUMN_WIDTH: Rems = rems(25.);

/// One welcome row. A Button centers its content, so the trailing spacer takes the
/// leftover width and leaves the icons and labels on one left spine.
fn welcome_row(id: &'static str, icon: impl Into<Icon>, label: impl Into<SharedString>) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .ghost()
        .w_full()
        .icon(icon)
        .label(label)
        .child(div().flex_1())
}

/// A footer link on the welcome page: muted text that opens `url` in the browser.
fn welcome_link(id: &'static str, label: impl Into<SharedString>, url: &'static str) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .link()
        .xsmall()
        .label(label)
        .on_click(move |_, _, cx| cx.open_url(url))
}

impl Condr {
    /// What a Server with no Workspace shows: the brand, then the ways in.
    fn render_welcome(
        &self,
        key: ConnectionKey,
        can_mutate: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open_owner = cx.weak_entity();
        let connect_owner = cx.weak_entity();
        let first_run_owner = cx.weak_entity();
        let way_row = |way: NewWorkspaceWay| {
            let owner = cx.weak_entity();
            welcome_row(way.id(), way.icon(), way.title())
                .disabled(!can_mutate)
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        this.open_new_workspace(key, Some(way), window, cx)
                    });
                })
        };
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_8()
            .child(
                h_flex()
                    .gap_4()
                    .items_center()
                    .child(img(APP_LOGO).size_12())
                    .child(
                        div()
                            .text_xl()
                            .child(t!("workspace.welcome.title", app = condr_core::APP_NAME)),
                    ),
            )
            .child(
                v_flex()
                    .w(WELCOME_COLUMN_WIDTH)
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_3()
                            .pb_1()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(t!("workspace.welcome.get_started")),
                            )
                            .child(Separator::horizontal().flex_1()),
                    )
                    .child(
                        welcome_row(
                            "open-project",
                            IconName::FolderOpen,
                            t!("new_workspace.way.open_project"),
                        )
                        .disabled(!can_mutate)
                        .on_click(move |_, window, cx| {
                            let _ = open_owner.update(cx, |this, cx| {
                                this.choose_workspace_directory_on(key, window, cx)
                            });
                        }),
                    )
                    .child(way_row(NewWorkspaceWay::CloneRepository))
                    .child(way_row(NewWorkspaceWay::NewDirectory))
                    .child(
                        welcome_row(
                            "connect-remote-device",
                            CondrIconName::ServerPlus,
                            t!("workspace.welcome.connect_remote_device"),
                        )
                        .on_click(move |_, window, cx| {
                            let _ = connect_owner
                                .update(cx, |this, cx| this.open_add_device(None, window, cx));
                        }),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(welcome_link("welcome-github", "GitHub", REPOSITORY_URL))
                    .child("·")
                    .child(welcome_link(
                        "welcome-docs",
                        t!("workspace.welcome.docs"),
                        DOCS_URL,
                    ))
                    .when(self.local_device().is_some(), |links| {
                        links.child("·").child(
                            Button::new("welcome-first-run")
                                .debug_selector(|| "welcome-first-run".into())
                                .link()
                                .xsmall()
                                .label(t!("first_run.title"))
                                .on_click(move |_, _, cx| {
                                    let _ = first_run_owner
                                        .update(cx, |this, cx| this.open_first_run(cx));
                                }),
                        )
                    }),
            )
            .into_any_element()
    }
}

/// The Kit's own inset before the title bar's content: room for macOS traffic lights,
/// a small margin elsewhere. Private to the Kit, so mirrored here to line the sidebar
/// segment up with the sidebar below it.
#[cfg(target_os = "macos")]
pub(super) const TITLE_BAR_LEFT_PADDING: Pixels = px(80.);
#[cfg(not(target_os = "macos"))]
pub(super) const TITLE_BAR_LEFT_PADDING: Pixels = px(12.);
/// The Kit Sidebar pads its content by this much, so the title segment ends its own
/// content on the same line and the buttons down the right edge line up.
pub(super) const SIDEBAR_CONTENT_GUTTER: Pixels = px(12.);
/// A small icon-only Kit button: the least the title segment must hold for its toggle.
const TITLE_TOGGLE_SLOT: Pixels = px(24.);

/// The main window's title bar continues the sidebars and the Workspace: its left segment
/// is the sidebar's width and color, its middle segment hosts the Tab strip, and the open
/// right sidebar's header closes it above that sidebar (ADR 0076), so each column reads as
/// one surface and the Panes get the height a separate strip took. The Kit still draws the
/// window controls and moves the window from empty space.
///
/// `tabs_width` is the Tab strip's width while the right sidebar is drawn: the header then
/// takes the rest up to the window controls, and once open its edge meets the sidebar's.
/// `title_sidebar_width` is the left sidebar's width as drawn, springing or not.
#[allow(clippy::too_many_arguments)]
fn workspace_title_bar(
    title: String,
    title_sidebar_width: Pixels,
    sidebar_collapsed: bool,
    tab_strip: Option<AnyElement>,
    actions: Option<AnyElement>,
    bring_back: Option<AnyElement>,
    tabs_width: Option<Pixels>,
    right_header: Option<AnyElement>,
    owner: WeakEntity<Condr>,
    cx: &App,
) -> TitleBar {
    let theme = cx.theme();
    let toggle_label = if sidebar_collapsed {
        t!("workspace.expand_sidebar")
    } else {
        t!("workspace.collapse_sidebar")
    };
    let toggle_icon = if sidebar_collapsed {
        IconName::PanelLeftOpen
    } else {
        IconName::PanelLeftClose
    };
    let toggle_owner = owner.clone();
    let end_owner = owner.clone();
    // On macOS a collapsed sidebar is narrower than the traffic-light inset, so the
    // segment cannot match it: it sizes to its toggle instead and drops the border that
    // could no longer line up with the sidebar below.
    let segment_width = title_sidebar_width - TITLE_BAR_LEFT_PADDING;
    let segment_fits = segment_width >= TITLE_TOGGLE_SLOT + SIDEBAR_CONTENT_GUTTER;
    TitleBar::new()
        .h(WORKSPACE_TITLE_BAR_HEIGHT)
        // The sidebar's color reaches the window edge, traffic-light inset included.
        .bg(theme.sidebar)
        // The Kit draws the bottom edge, so it runs under its window controls too.
        .border_color(theme.border)
        .child(
            h_flex()
                .h_full()
                .w_full()
                .min_w_0()
                .on_prepaint(move |bounds, window, cx| {
                    let _ = end_owner.update(cx, |this, _| {
                        this.window_view_mut(window).title_bar_end = Some(bounds.right());
                    });
                })
                .child(
                    h_flex()
                        .debug_selector(|| "title-sidebar".into())
                        .flex_none()
                        .h_full()
                        .pr(SIDEBAR_CONTENT_GUTTER)
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .when(segment_fits, |this| {
                            this.w(segment_width)
                                .border_r_1()
                                .border_color(theme.sidebar_border)
                        })
                        .when(!sidebar_collapsed, |this| {
                            this.child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .flex_shrink_0()
                                    .min_w_0()
                                    .child(img(APP_LOGO).size_4().flex_shrink_0())
                                    .child(div().min_w_0().truncate().child(title)),
                            )
                        })
                        .child(
                            Button::new("toggle-sidebar")
                                .debug_selector(|| "toggle-sidebar".into())
                                .ghost()
                                .small()
                                .icon(Icon::new(toggle_icon))
                                .tooltip_with_action(
                                    toggle_label.clone(),
                                    &ToggleSidebar,
                                    Some(SHORTCUT_CONTEXT),
                                )
                                .accessibility_label(toggle_label)
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .on_click(move |_, window, cx| {
                                    let _ = toggle_owner
                                        .update(cx, |this, cx| this.toggle_sidebar(window, cx));
                                }),
                        ),
                )
                .child(
                    // The Tab strip yields to the actions, Run and "Open in": they keep
                    // their width and the strip truncates. Its width is a basis, not a size:
                    // a shutting right sidebar's header shrinks below the window controls,
                    // and a fixed width would push them past the window's edge.
                    h_flex()
                        .map(|this| match tabs_width {
                            Some(width) => this.flex_basis(width),
                            None => this.flex_1(),
                        })
                        .min_w_0()
                        .h_full()
                        .children(tab_strip)
                        .children(actions)
                        .children(bring_back),
                )
                .children(right_header),
        )
}

impl Render for Condr {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A detached window being closed draws once more after its view went back.
        if !self.owns_window(window) {
            return div().into_any_element();
        }
        self.ask_file_prompts(window, cx);
        self.ask_run_settings(window);
        self.note_place(window);
        if self.window_view(window).page == ContentPage::Settings
            && let Some(settings) = self.settings.clone()
        {
            return self.render_settings_window(settings, window, cx);
        }
        let owner = cx.entity();
        let sidebar = self
            .window_view_mut(window)
            .sidebar
            .get_or_insert_with(|| cx.new(|cx| super::left_sidebar::LeftSidebar::new(&owner, cx)))
            .clone();
        let right_sidebar = self
            .window_view_mut(window)
            .right_sidebar
            .get_or_insert_with(|| cx.new(|cx| super::right_sidebar::RightSidebar::new(&owner, cx)))
            .clone();
        let tasks_board = self.in_tasks_mode(self.window_view(window)).then(|| {
            let owner = cx.entity();
            self.window_view_mut(window)
                .tasks
                .board
                .get_or_insert_with(|| cx.new(|cx| super::tasks::TasksBoard::new(&owner, cx)))
                .clone()
        });
        let view = self.window_view(window);
        let workspace_owner = cx.weak_entity();
        let sidebar_toggle_owner = cx.weak_entity();
        let WorkspaceChrome {
            tab_strip,
            actions,
            body,
        } = match tasks_board {
            // Tasks mode covers the content area as the Ports page does, the sidebar
            // beside it and the right sidebar under it (ADR 0068).
            Some(board) => WorkspaceChrome {
                tab_strip: Some(self.render_tasks_title(view.scope == WindowScope::Main, cx)),
                actions: None,
                body: div()
                    .debug_selector(|| "tasks-mode".into())
                    .size_full()
                    .child(self.render_tasks_body(view, board, cx))
                    .into_any_element(),
            },
            None => self.render_workspace(view, cx),
        };
        let shown_sidebar = self.shown_right_sidebar(view);
        let strip = shown_sidebar
            .as_ref()
            .map(|shown| self.render_right_sidebar_strip(shown, cx));
        // Each sidebar springs to its width; the chrome around it follows, and a terminal
        // keeps its size until both settle, then is resized once (`sidebars_moving`).
        let was_moving = view.left_motion.moving() || view.right_motion.moving();
        let reduce_motion = cx.reduce_motion();
        let left_open = view
            .left_motion
            .progress(!view.sidebars.collapsed, reduce_motion);
        let left_width = width_between(COLLAPSED_SIDEBAR_WIDTH, view.sidebars.width, left_open);
        let shown_for = shown_sidebar
            .as_ref()
            .map(|shown| (shown.key, shown.workspace_id));
        if view.right_motion_for.replace(shown_for) != shown_for {
            view.right_motion.land();
        }
        let right_open = shown_sidebar.as_ref().map_or(0., |shown| {
            view.right_motion.progress(shown.open, reduce_motion)
        });
        let right_width = view.sidebars.right_width * right_open;
        let moving = view.left_motion.moving() || view.right_motion.moving();
        if moving {
            window.request_animation_frame();
        } else if was_moving {
            // A terminal's panel is cached: the frame they settle on measures them again.
            let panels: Vec<_> = self.panels.values().cloned().collect();
            cx.defer(move |cx| {
                for panel in panels {
                    panel.update(cx, |_, cx| cx.notify());
                }
            });
        }
        // Drawn while open or shutting.
        let drawn_sidebar = shown_sidebar.as_ref().filter(|_| right_open > 0.);
        let right_header = drawn_sidebar.map(|shown| self.render_right_sidebar_header(shown, cx));
        let right_column = drawn_sidebar
            .map(|_| AnyView::from(right_sidebar).cached(StyleRefinement::default().size_full()));
        // The Tab strip's end springs from beside the open sidebar to where it ends with the
        // sidebar shut, by the same amount open as the column, so the title bar and the column
        // settle together. Its shut end is short of the column's by the window controls.
        let tabs_width = drawn_sidebar.map(|_| {
            let viewport = window.viewport_size().width;
            let shut = view
                .title_bar_end
                .unwrap_or(viewport - RIGHT_SIDEBAR_STRIP_WIDTH)
                - left_width;
            let open =
                viewport - view.sidebars.right_width - RIGHT_SIDEBAR_STRIP_WIDTH - left_width;
            (shut + (open - shut) * right_open).max(px(0.))
        });
        // The Tasks window draws Tasks alone, as a Tab window draws its Tab (ADR 0069).
        let tab_window = matches!(view.scope, WindowScope::Tab(..) | WindowScope::Tasks);
        let title = self.window_title(view.scope);
        let bring_back =
            (view.scope != WindowScope::Main).then(|| bring_back_button(cx.weak_entity()));
        let workspace = div()
            .size_full()
            // A flex item's minimum defaults to its content: without this a Pane whose
            // header text is wider than its slot pushes the whole column past the
            // window, and the Dock's stack adopts that width as its container.
            .min_w(px(0.))
            .on_prepaint(move |bounds, window, cx| {
                let _ = workspace_owner.update(cx, |this, _| {
                    let view = this.window_view_mut(window);
                    view.workspace_size = bounds.size;
                    view.workspace_right_width = right_width;
                });
            })
            .child(body)
            .into_any_element();
        div()
            .key_context(SHORTCUT_CONTEXT)
            .relative()
            .track_focus(&view.focus_handle)
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            // Dragging a Tab, Workspace or Device out of the window detaches it (ADR 0043).
            .on_drag_move(cx.listener(|this, event: &DragMoveEvent<AnyDrag>, _, cx| {
                if let Some(tab) = event.drag(cx).value().downcast_ref::<DraggedTab>() {
                    this.track_drag_out(WindowScope::Tab(tab.key, tab.tab_id));
                }
            }))
            .on_drag_move(cx.listener(
                |this, event: &DragMoveEvent<left_sidebar::DraggedWorkspace>, _, cx| {
                    let workspace = event.drag(cx);
                    this.track_drag_out(WindowScope::Workspace(
                        workspace.key,
                        workspace.workspace_id,
                    ));
                },
            ))
            .on_drag_move(cx.listener(
                |this, event: &DragMoveEvent<left_sidebar::DraggedServer>, _, cx| {
                    this.track_drag_out(WindowScope::Device(event.drag(cx).key));
                },
            ))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.drag_out = None))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.release_outside(event.position, window, cx)
                }),
            )
            .on_action(cx.listener(Self::action_terminal_tab))
            .on_action(cx.listener(Self::action_terminal_back_tab))
            .on_action(cx.listener(Self::action_add_server))
            .on_action(cx.listener(Self::action_reconnect))
            .on_action(cx.listener(Self::action_new_workspace))
            .on_action(cx.listener(Self::action_new_tab))
            .on_action(cx.listener(Self::action_new_chat))
            .on_action(cx.listener(Self::action_open_past_conversations))
            .on_action(cx.listener(Self::action_open_settings))
            // Only while the local Device is connected, so the app menu greys it out
            // otherwise (ADR 0105).
            .when(self.local_device().is_some(), |this| {
                this.on_action(cx.listener(Self::action_open_first_run_setup))
            })
            .on_action(cx.listener(Self::action_open_search))
            .on_action(|_: &MinimizeWindow, window, _| window.minimize_window())
            .on_action(|_: &ZoomWindow, window, _| window.zoom_window())
            .on_action(|_: &ToggleFullScreen, window, _| window.toggle_fullscreen())
            .on_action(cx.listener(Self::action_rename_workspace))
            .on_action(cx.listener(Self::action_run))
            .on_action(cx.listener(Self::action_edit_run_configurations))
            .on_action(cx.listener(Self::action_rename_tab))
            .on_action(cx.listener(Self::action_close_pane))
            .on_action(cx.listener(Self::action_close_tab))
            .on_action(cx.listener(Self::action_close_workspace))
            .on_action(cx.listener(Self::action_quit_app))
            .on_action(cx.listener(Self::action_next_tab))
            .on_action(cx.listener(Self::action_previous_tab))
            .on_action(cx.listener(Self::action_activate_tab))
            .on_action(cx.listener(Self::action_split_right))
            .on_action(cx.listener(Self::action_split_down))
            .on_action(cx.listener(Self::action_focus_left))
            .on_action(cx.listener(Self::action_focus_right))
            .on_action(cx.listener(Self::action_focus_up))
            .on_action(cx.listener(Self::action_focus_down))
            .on_action(cx.listener(Self::action_resize_left))
            .on_action(cx.listener(Self::action_resize_right))
            .on_action(cx.listener(Self::action_resize_up))
            .on_action(cx.listener(Self::action_resize_down))
            .on_action(cx.listener(Self::action_swap_left))
            .on_action(cx.listener(Self::action_swap_right))
            .on_action(cx.listener(Self::action_swap_up))
            .on_action(cx.listener(Self::action_swap_down))
            .on_action(cx.listener(Self::action_toggle_zoom))
            .on_action(cx.listener(Self::action_find))
            .on_action(cx.listener(Self::action_toggle_sidebar))
            .on_action(cx.listener(Self::action_toggle_right_sidebar))
            .on_action(cx.listener(Self::action_open_git_graph))
            .on_action(cx.listener(Self::action_toggle_tasks))
            .on_action(cx.listener(Self::action_toggle_experts))
            .on_action(cx.listener(Self::action_toggle_ports))
            .on_action(cx.listener(Self::action_new_task))
            .on_action(cx.listener(Self::action_next_workspace))
            .on_action(cx.listener(Self::action_previous_workspace))
            .on_action(cx.listener(Self::action_next_agent))
            .on_action(cx.listener(Self::action_previous_agent))
            .on_action(cx.listener(Self::action_go_back))
            .on_action(cx.listener(Self::action_go_forward))
            .child(back_forward_buttons(cx.weak_entity()))
            .size_full()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            // Client-side title bar on every platform, as Zed does; the OS title for the
            // taskbar is set separately when the window opens. A Tab window draws its Tab
            // alone: no Tab strip and no sidebars (ADR 0043).
            .map(|this| {
                if tab_window {
                    return this
                        .child(tab_window_title_bar(title, bring_back, cx))
                        .child(workspace);
                }
                let title_bar = workspace_title_bar(
                    title,
                    left_width,
                    view.sidebars.collapsed,
                    tab_strip,
                    actions,
                    bring_back,
                    tabs_width,
                    right_header,
                    sidebar_toggle_owner,
                    cx,
                );
                let columns =
                    // The sidebar keeps an absolute width, the way Zed sizes its docks: a
                    // resizable group would rescale it with the window on every resize.
                    // Dragging the handle on its right edge is the only thing that moves it.
                    h_flex()
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .on_drag_move(cx.listener(
                            |this, event: &DragMoveEvent<DraggedSidebar>, window, cx| {
                                let width = event.event.position.x - event.bounds.origin.x;
                                this.window_view_mut(window).sidebars.width =
                                    width.max(MIN_SIDEBAR_WIDTH).min(MAX_SIDEBAR_WIDTH).round();
                                this.schedule_state_save(cx);
                                cx.notify();
                            },
                        ))
                        // The right sidebar mirrors it: its handle is on its left edge.
                        .on_drag_move(cx.listener(
                            |this, event: &DragMoveEvent<DraggedRightSidebar>, window, cx| {
                                let right = event.bounds.origin.x + event.bounds.size.width;
                                let width = right - event.event.position.x;
                                this.window_view_mut(window).sidebars.right_width = width
                                    .max(MIN_RIGHT_SIDEBAR_WIDTH)
                                    .min(MAX_RIGHT_SIDEBAR_WIDTH)
                                    .round();
                                this.schedule_state_save(cx);
                                cx.notify();
                            },
                        ))
                        .child(
                            div()
                                .debug_selector(|| "condr-sidebar".into())
                                .relative()
                                .w(left_width)
                                .flex_none()
                                .h_full()
                                .when(moving, |this| this.overflow_hidden())
                                // Laid out at the width it settles at and uncovered from the
                                // window's edge, so nothing in it reflows as it springs.
                                .child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .h_full()
                                        .w(view.sidebar_layout_width())
                                        .child(
                                            AnyView::from(sidebar)
                                                .cached(StyleRefinement::default().size_full()),
                                        ),
                                )
                                // Kit's handle inside its trailing edge, as Kit's Dock puts
                                // a left panel's: its line is the sidebar's border. It
                                // swallows the press so the row under it is not clicked.
                                .when(!view.sidebars.collapsed, |this| {
                                    this.child(
                                        resize_handle("condr-sidebar-resize", Axis::Horizontal)
                                            .inside(HandleEdge::Trailing)
                                            .debug_selector(|| "condr-sidebar-resize".into())
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation()
                                            })
                                            .on_drag(DraggedSidebar, |_, _, _, cx| {
                                                cx.new(|_| EmptyView)
                                            }),
                                    )
                                }),
                        )
                        .child(workspace)
                        .when_some(right_column, |this, column| {
                            this.child(
                                div()
                                    .debug_selector(|| "condr-right-sidebar-column".into())
                                    .relative()
                                    .w(right_width)
                                    .flex_none()
                                    .h_full()
                                    .when(moving, |this| this.overflow_hidden())
                                    // As the left one, from the window's right edge.
                                    .child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .right_0()
                                            .h_full()
                                            .w(view.sidebars.right_width)
                                            .child(column),
                                    )
                                    // Inside its leading edge, as Kit's Dock puts a right
                                    // panel's.
                                    .child(
                                        resize_handle(
                                            "condr-right-sidebar-resize",
                                            Axis::Horizontal,
                                        )
                                        .inside(HandleEdge::Leading)
                                        .debug_selector(|| "condr-right-sidebar-resize".into())
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_drag(DraggedRightSidebar, |_, _, _, cx| {
                                            cx.new(|_| EmptyView)
                                        }),
                                    ),
                            )
                        });
                // The strip runs the window's full height on macOS, whose title bar has no
                // controls at that end; elsewhere they hold the corner and it starts below.
                if cfg!(target_os = "macos") {
                    this.child(
                        h_flex()
                            .size_full()
                            .min_h_0()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .child(title_bar)
                                    .child(columns),
                            )
                            .children(strip),
                    )
                } else {
                    this.child(title_bar).child(columns.children(strip))
                }
            })
            .when(self.fps_monitor, |this| this.child(fps_monitor(window, cx)))
            .into_any_element()
    }
}

impl Condr {
    /// The main window while Settings covers it (ADR 0089): its title bar and page, with the
    /// window's keys and the actions that still apply.
    fn render_settings_window(
        &mut self,
        settings: Entity<SettingsView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = self.window_view(window);
        div()
            .key_context(SHORTCUT_CONTEXT)
            .track_focus(&view.focus_handle)
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            .on_action(cx.listener(Self::action_go_back))
            .on_action(cx.listener(Self::action_go_forward))
            .on_action(cx.listener(Self::action_open_settings))
            // Only while the local Device is connected, so the app menu greys it out
            // otherwise (ADR 0105).
            .when(self.local_device().is_some(), |this| {
                this.on_action(cx.listener(Self::action_open_first_run_setup))
            })
            .on_action(cx.listener(Self::action_close_settings))
            .on_action(cx.listener(Self::action_open_search))
            .on_action(cx.listener(Self::action_add_server))
            .on_action(cx.listener(Self::action_quit_app))
            .on_action(|_: &MinimizeWindow, window, _| window.minimize_window())
            .on_action(|_: &ZoomWindow, window, _| window.zoom_window())
            .on_action(|_: &ToggleFullScreen, window, _| window.toggle_fullscreen())
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(back_forward_buttons(cx.weak_entity()))
            .child(self.render_settings(settings, window, cx))
            .when(self.fps_monitor, |this| this.child(fps_monitor(window, cx)))
            .into_any_element()
    }
}

/// "Bring Back" in a detached window's title bar: the same as closing it (ADR 0043).
fn bring_back_button(owner: WeakEntity<Condr>) -> AnyElement {
    h_flex()
        .flex_none()
        .h_full()
        .items_center()
        .pr_3()
        // Inside the title bar an unclaimed press starts a window move on Windows.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            Button::new("bring-back-window")
                .debug_selector(|| "bring-back-window".into())
                .ghost()
                .small()
                .icon(Icon::new(gpui_kit::assets::IconName::SquareArrowDownLeft))
                .label(t!("workspace.bring_back"))
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| this.bring_back_and_close(window, cx));
                }),
        )
        .into_any_element()
}

/// A Tab window's title bar: its name and Bring Back, with neither Tab strip nor sidebar.
fn tab_window_title_bar(title: String, bring_back: Option<AnyElement>, cx: &App) -> TitleBar {
    TitleBar::new()
        .h(WORKSPACE_TITLE_BAR_HEIGHT)
        .bg(cx.theme().title_bar)
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .h_full()
                .w_full()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(img(APP_LOGO).size_4().flex_shrink_0())
                .child(div().min_w_0().flex_1().truncate().child(title))
                .children(bring_back),
        )
}

impl Condr {
    /// What the content area shows of a Device, Workspace or Tab another window draws:
    /// where it went, and the way back (ADR 0043).
    pub(super) fn render_shown_elsewhere(
        &self,
        scope: WindowScope,
        handle: AnyWindowHandle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown_elsewhere = match scope {
            WindowScope::Main => t!("workspace.shown_elsewhere.main"),
            WindowScope::Device(_) => t!("workspace.shown_elsewhere.device"),
            WindowScope::Workspace(..) => t!("workspace.shown_elsewhere.workspace"),
            WindowScope::Tab(..) => t!("workspace.shown_elsewhere.tab"),
            WindowScope::Tasks => t!("workspace.shown_elsewhere.tasks"),
        };
        let owner = cx.weak_entity();
        v_flex()
            .debug_selector(|| "shown-elsewhere".into())
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(shown_elsewhere),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("go-to-window")
                            .debug_selector(|| "go-to-window".into())
                            .primary()
                            .label(t!("workspace.go_to_window"))
                            .on_click(move |_, _, cx| {
                                let _ = handle.update(cx, |_, window, _| window.activate_window());
                            }),
                    )
                    .child(
                        Button::new("bring-back")
                            .debug_selector(|| "bring-back".into())
                            .icon(Icon::new(gpui_kit::assets::IconName::SquareArrowDownLeft))
                            .label(t!("workspace.bring_back"))
                            .on_click(move |_, _, cx| {
                                let owner = owner.clone();
                                let _ = handle.update(cx, |_, window, cx| {
                                    owner.update(cx, |this, cx| {
                                        this.bring_back_and_close(window, cx)
                                    })
                                });
                            }),
                    ),
            )
            .into_any_element()
    }
}
