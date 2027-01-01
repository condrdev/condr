mod agents;
mod device_card;
mod drag_drop;
mod icon;
mod item;

use super::device_details::{LinkText, MachineText};
use super::*;
use crate::widgets::icons::CondrIconName;
use device_card::DeviceCard;
use item::*;
use rust_i18n::t;

pub(super) use agents::AgentsOrder;
pub(super) use drag_drop::*;
pub(super) use icon::*;

/// Which rows top the sidebar (ADR 0091). Settings > Sidebar hides any of them; what a
/// hidden row opens still opens from Search and its shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SidebarEntries {
    pub(super) search: bool,
    pub(super) tasks: bool,
    pub(super) experts: bool,
    /// Forward Ports, in every window that shows it (ADR 0094).
    pub(super) ports: bool,
}

impl Default for SidebarEntries {
    fn default() -> Self {
        Self {
            search: true,
            tasks: true,
            experts: true,
            ports: true,
        }
    }
}

impl Condr {
    pub(super) fn set_sidebar_entries(&mut self, entries: SidebarEntries, cx: &mut Context<Self>) {
        if self.sidebar_entries == entries {
            return;
        }
        self.sidebar_entries = entries;
        self.save_sidebar_entries(cx);
        cx.notify();
    }
}

/// The left sidebar as a view of its own. A terminal frame notifies only its Panel, and
/// GPUI then re-renders every ancestor up to `Condr`; cached, the sidebar keeps its last
/// render through them and is built again only when `Condr` notifies (ADR 0068).
pub(super) struct LeftSidebar {
    owner: WeakEntity<Condr>,
    _owner_changed: Subscription,
}

impl LeftSidebar {
    pub(super) fn new(owner: &Entity<Condr>, cx: &mut Context<Self>) -> Self {
        Self {
            owner: owner.downgrade(),
            // Everything the sidebar shows lives on `Condr`, which notifies when it changes.
            _owner_changed: cx.observe(owner, |_, _, cx| cx.notify()),
        }
    }
}

impl Render for LeftSidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.owner
            .update(cx, |condr, cx| {
                // A detached window being closed draws once more after its view went back.
                if !condr.owns_window(window) {
                    return div().into_any_element();
                }
                let condr = &*condr;
                condr.render_sidebar(condr.window_view(window), window, cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

/// The Workspace row's trailing column: its agents' states beside the name and `↑ ↓`
/// beside the branch. The two boxes take `DETAIL_LINE_HEIGHTS` so they sit level with
/// the row's own two lines.
fn workspace_suffix(
    summary: &[(SidebarStatusVisual, usize)],
    upstream: Option<&[UpstreamCount]>,
    cx: &App,
) -> AnyElement {
    let states = status_counts(summary, cx);
    v_flex()
        .items_end()
        .justify_center()
        .child(states.h(DETAIL_LINE_HEIGHTS.0))
        .child(
            div()
                .h(DETAIL_LINE_HEIGHTS.1)
                .line_height(DETAIL_LINE_HEIGHTS.1)
                .text_xs()
                .children(upstream.map(|counts| upstream_label(counts, cx))),
        )
        .into_any_element()
}

/// Pin or Unpin, in a Workspace's menu or an Agent's (ADR 0103).
fn pin_menu_item(
    pinned: bool,
    connected: bool,
    toggle: impl Fn(&mut App) + 'static,
) -> PopupMenuItem {
    let (label, icon) = if pinned {
        (t!("sidebar.unpin"), Glyph::PinOff)
    } else {
        (t!("sidebar.pin"), Glyph::Pin)
    };
    PopupMenuItem::new(label)
        .icon(menu_icon(icon))
        .disabled(!connected)
        .on_click(move |_, _, cx| toggle(cx))
}

/// An Agent row's menu, in the tree and in the Agents section (ADR 0118).
pub(super) fn agent_menu(
    owner: WeakEntity<Condr>,
    connection: &ServerConnection,
    pane_id: PaneId,
) -> impl Fn(PopupMenu, &mut Window, &mut App) -> PopupMenu + use<> {
    let key = connection.key;
    let connected = connection.can_mutate();
    let model = &connection.model;
    let pane = connection
        .session()
        .and_then(|session| session.pane(pane_id));
    let pinned = pane.is_some_and(|pane| pane.pinned());
    // Unread is a Done nobody has looked at (ADR 0052), so only a read Done can become it.
    let read = !model.agent_unseen().contains(&pane_id)
        && (model.agents().get(&pane_id))
            .is_some_and(|agent| agent.state == condr_core::AgentState::Done);
    move |menu, _, _| {
        let rename_owner = owner.clone();
        let pin_owner = owner.clone();
        let unread_owner = owner.clone();
        let close_owner = owner.clone();
        menu.item(
            PopupMenuItem::new(t!("sidebar.agent_menu.rename"))
                .icon(menu_icon(Glyph::Pencil))
                .disabled(!connected)
                .on_click(move |_, window, cx| {
                    let _ = rename_owner.update(cx, |this, cx| {
                        this.prompt_rename_agent_on(key, pane_id, window, cx)
                    });
                }),
        )
        .item(pin_menu_item(pinned, connected, move |cx| {
            let _ = pin_owner.update(cx, |this, _| {
                this.send_layout_to(
                    key,
                    LayoutCommand::PinPane {
                        pane_id,
                        pinned: !pinned,
                    },
                )
            });
        }))
        .item(
            PopupMenuItem::new(t!("sidebar.agent_menu.mark_unread"))
                .icon(menu_icon(Glyph::CircleDot))
                .disabled(!connected || !read)
                .on_click(move |_, _, cx| {
                    let _ = unread_owner.update(cx, |this, _| this.mark_agent_unread(key, pane_id));
                }),
        )
        .separator()
        .item(
            PopupMenuItem::new(t!("sidebar.agent_menu.close"))
                .icon(menu_icon(IconName::Close))
                .disabled(!connected)
                .on_click(move |_, window, cx| {
                    let _ = close_owner
                        .update(cx, |this, cx| this.close_agent_on(key, pane_id, window, cx));
                }),
        )
    }
}

/// How a Pane's agent shows in the sidebar, the bell over its state while it wants a
/// person; `None` when the Pane runs no agent.
pub(super) fn pane_sidebar_status(
    model: &SessionModel,
    pane_id: PaneId,
) -> Option<SidebarStatusVisual> {
    model.agents().get(&pane_id)?;
    let state = model.agent_display_state(pane_id)?;
    Some(if model.attention().contains(&pane_id) {
        BELL_SIDEBAR_STATUS
    } else {
        agent_sidebar_status(state)
    })
}

/// A Device's connection, before its name: a monitor for this machine and a server for
/// any other, green when connected, amber while its Server runs another build (ADR 0027)
/// or while it connects, fading then, grey when disconnected, and a crashed server in red
/// when the last try failed.
pub(super) fn device_status(
    key: ConnectionKey,
    local: bool,
    status: ConnectionStatus,
    other_build: bool,
    failed: bool,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let device = if local { Glyph::Monitor } else { Glyph::Server };
    let (glyph, color) = match status {
        ConnectionStatus::Connected if other_build => (device, theme.warning),
        ConnectionStatus::Connected => (device, theme.success),
        ConnectionStatus::Connecting => (device, theme.warning),
        ConnectionStatus::Disconnected if failed => (Glyph::ServerCrash, theme.danger),
        ConnectionStatus::Disconnected => (device, theme.muted_foreground),
    };
    // Kit's Icon is this SVG, without the fade it cannot take.
    let icon = svg()
        .path(glyph.path())
        .size_3p5()
        .flex_shrink_0()
        .text_color(color);
    div()
        .debug_selector(move || format!("device-status-{key}"))
        .child(if status == ConnectionStatus::Connecting {
            fading(icon)
        } else {
            icon
        })
        .into_any_element()
}

/// A mark at the Device heading's right end when there is something to act on: an amber
/// triangle for another build (ADR 0027) that hides on click, or a red alert for a failed
/// connection that connects on click. Hovering either says why.
fn device_mark(
    key: ConnectionKey,
    status: ConnectionStatus,
    build_notice: Option<String>,
    failure: Option<String>,
    owner: WeakEntity<Condr>,
    cx: &App,
) -> Option<AnyElement> {
    let (id, glyph, color, tooltip) = match status {
        ConnectionStatus::Connected => (
            "build-notice",
            Glyph::TriangleAlert,
            cx.theme().warning,
            t!("sidebar.build_notice_tooltip", notice = build_notice?),
        ),
        ConnectionStatus::Disconnected => (
            "connect-indicator",
            Glyph::CircleAlert,
            cx.theme().danger,
            t!("sidebar.not_connected_tooltip", reason = failure?),
        ),
        ConnectionStatus::Connecting => return None,
    };
    Some(
        Button::new((id, key))
            .debug_selector(move || format!("{id}-{key}"))
            .ghost()
            .xsmall()
            .compact()
            .icon(Icon::new(glyph).text_color(color))
            .tooltip(tooltip)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let _ = owner.update(cx, |this, cx| {
                    if status == ConnectionStatus::Connected {
                        if let Some(connection) = this.connection_mut(key) {
                            connection.build_notice_dismissed = true;
                        }
                        cx.notify();
                    } else {
                        this.connect_server(key, window, cx);
                    }
                });
            })
            .into_any_element(),
    )
}

impl Condr {
    fn toggle_device_fold(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        connection.folded = !connection.folded;
        self.schedule_state_save(cx);
        cx.notify();
    }
}

/// Agents counted by state, `✓2 ◐1`: a folded Workspace's or a folded Device's.
fn status_counts(summary: &[(SidebarStatusVisual, usize)], cx: &App) -> Div {
    h_flex()
        .items_center()
        .gap_x_1p5()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .children(summary.iter().map(|(status, count)| {
            h_flex()
                .items_center()
                .gap_x_0p5()
                .children(status_badge(*status, cx))
                .child(count.to_string())
        }))
}

/// `↑2` or `↓1` against the upstream, in the tone it shows in.
pub(in crate::app) type UpstreamCount = (String, SidebarIconTone);

/// Ahead in green and behind in amber; `None` while in sync, so a quiet row stays quiet.
pub(in crate::app) fn upstream_counts(
    upstream: condr_core::GitUpstream,
) -> Option<Vec<UpstreamCount>> {
    let counts: Vec<_> = [
        (upstream.ahead, "↑", SidebarIconTone::Success),
        (upstream.behind, "↓", SidebarIconTone::Warning),
    ]
    .into_iter()
    .filter(|(count, ..)| *count > 0)
    .map(|(count, arrow, tone)| (format!("{arrow}{count}"), tone))
    .collect();
    (!counts.is_empty()).then_some(counts)
}

pub(in crate::app) fn upstream_label(counts: &[UpstreamCount], cx: &App) -> AnyElement {
    h_flex()
        .gap_1()
        .children(
            counts
                .iter()
                .map(|(count, tone)| div().text_color(tone.color(cx)).child(count.clone())),
        )
        .into_any_element()
}

/// Moves the dragged connection before or after the target connection. Returns
/// whether the order changed.
pub(super) fn reorder_connection(
    connections: &mut Vec<ServerConnection>,
    dragged: ConnectionKey,
    target: ConnectionKey,
    after: bool,
) -> bool {
    let Some(from) = connections.iter().position(|c| c.key == dragged) else {
        return false;
    };
    let Some(to) = connections.iter().position(|c| c.key == target) else {
        return false;
    };
    let Some(to) = drop_index(from, to, after) else {
        return false;
    };
    let connection = connections.remove(from);
    connections.insert(to, connection);
    true
}

impl Condr {
    fn move_server(
        &mut self,
        dragged: ConnectionKey,
        target: ConnectionKey,
        after: bool,
        cx: &mut Context<Self>,
    ) {
        if reorder_connection(&mut self.connections, dragged, target, after) {
            // ponytail: the saved order only covers TCP servers, so the local
            // server always loads first again after a restart.
            self.save_servers(cx);
        }
    }

    /// A new Agent process in `pane_id` reopens its Workspace's row; a repeat does not undo
    /// a manual collapse.
    pub(super) fn open_sidebar_workspace_of(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace_id) = self
            .connection(key)
            .and_then(ServerConnection::session)
            .and_then(|session| session.workspace_for_pane(pane_id))
            .map(|workspace| workspace.id())
        else {
            return;
        };
        if let Some(view) = self.workspace_view_mut(key, workspace_id) {
            view.sidebar_open = true;
        }
        self.schedule_state_save(cx);
        cx.notify();
    }

    /// A Workspace row's chevron, or a click on its selected row, folds or unfolds it.
    fn toggle_sidebar_workspace(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self
            .connection_mut(key)
            .and_then(|connection| connection.workspace_views.get_mut(&workspace_id))
        else {
            return;
        };
        view.sidebar_open = !view.sidebar_open;
        self.schedule_state_save(cx);
        cx.notify();
    }

    /// The Workspaces seen for the first time since the last call start folded, except the
    /// one the active Device shows. Call after every structure change.
    pub(super) fn sync_workspace_views(&mut self) {
        let active = self.active_connection;
        for connection in &mut self.connections {
            let first_seen = std::mem::take(&mut connection.first_seen);
            if connection.key != active {
                continue;
            }
            let Some(shown) = connection
                .session()
                .and_then(|session| connection.viewed_workspace_id(session))
                .filter(|shown| first_seen.contains(shown))
            else {
                continue;
            };
            if let Some(view) = connection.workspace_views.get_mut(&shown) {
                view.sidebar_open = true;
            }
        }
    }

    pub(super) fn render_sidebar(
        &self,
        view: &WindowView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "test-support")]
        self.sidebar_render_count
            .set(self.sidebar_render_count.get() + 1);
        if view.sidebars.collapsed {
            return self.render_collapsed_sidebar(view, cx);
        }
        let owner = cx.weak_entity();
        // Above everything: Search, then Tasks and Experts in the main window only, then
        // Forward Ports, each unless Settings > Sidebar hides it (ADR 0068, ADR 0091,
        // ADR 0094).
        let page_entries = self.render_page_entries(view, cx);
        let needs_you = self.needs_you_items(view, cx);
        let agents = self.render_agents_section(view, window, cx);
        // A detached window lists only what it shows (ADR 0043).
        let scope = view.scope;
        let items = self
            .connections
            .iter()
            .filter(|connection| scope.lists_connection(connection.key))
            .map(|connection| {
                let key = connection.key;
                let server_target = DropTarget::Server { key, after: false };
                // Beside a page, Tasks mode or Ports, no Device or Workspace is lit, so a
                // click on any of them goes there rather than folding it.
                let active_server =
                    view.page == ContentPage::Workspace && key == self.presented_key(view);
                let connected = connection.can_mutate();
                let keeps_tasks = connection.model.tasks().is_some();
                let workspaces = connection
                    .presented_session()
                    .map(|session| {
                        let active_workspace = self.presented_workspace_id(key, session);
                        session
                            .workspaces()
                            .iter()
                            .filter(|workspace| scope.lists_workspace(key, workspace.id()))
                            .map(|workspace| {
                                let workspace_id = workspace.id();
                                let workspace_name = workspace.name().to_owned();
                                let git = connection.model.workspace_git().get(&workspace_id);
                                let own = git.and_then(WorkspaceGitSnapshot::root_repository);
                                // Every Workspace gets its second line, `detached` and no
                                // repository included, so the rows keep one height. Above
                                // several repositories it counts them (ADR 0073).
                                let detail = match (git, own) {
                                    (None, _) => t!("sidebar.no_git").into_owned(),
                                    (Some(_), Some(own)) => own
                                        .branch
                                        .clone()
                                        .unwrap_or_else(|| t!("sidebar.detached").into_owned()),
                                    (Some(git), None) => {
                                        let count = git.repositories.len();
                                        if count == 1 {
                                            t!("sidebar.repositories.one", count = count)
                                        } else {
                                            t!("sidebar.repositories.other", count = count)
                                        }
                                        .into_owned()
                                    }
                                };
                                let upstream =
                                    own.and_then(|own| own.upstream).and_then(upstream_counts);
                                let mut statuses = Vec::new();
                                let supports_worktrees = own
                                    .is_some_and(|own| !own.linked_worktree)
                                    && workspace.worktree().is_none();
                                let managed_worktree = workspace
                                    .worktree()
                                    .is_some_and(|association| association.is_managed());
                                let in_worktree = workspace.worktree().is_some();
                                let pinned = workspace.pinned();
                                let root_path = workspace.root_directory().display().to_string();
                                let branch = own.and_then(|own| own.branch.clone());
                                let local_root = self.local_root(key, workspace_id);
                                let files_label = self.file_manager.open_label();
                                let agents = workspace
                                    .tabs()
                                    .iter()
                                    .flat_map(|tab| tab.panes())
                                    .filter_map(|pane| {
                                        let pane_id = pane.id();
                                        let agent = connection.model.agents().get(&pane_id)?;
                                        let status =
                                            pane_sidebar_status(&connection.model, pane_id)?;
                                        statuses.push(status);
                                        let worker =
                                            Worker::in_pane(&connection.model, pane_id, agent.kind);
                                        let agent_label = worker.name();
                                        // The person's name for it, else what the agent is
                                        // doing; the mark already says which agent, so its
                                        // name is only the fallback before a title arrives.
                                        let row_label = connection
                                            .model
                                            .given_title(pane_id)
                                            .unwrap_or_else(|| agent_label.to_owned());
                                        let agent_owner = owner.clone();
                                        Some(
                                            CondrSidebarTreeItem::new(
                                                format!("sidebar-agent-{key}-{}", pane_id.as_u64()),
                                                format!("agent-{key}-{}", pane_id.as_u64()),
                                                format!("agent-label-{key}-{}", pane_id.as_u64()),
                                                row_label,
                                            )
                                            .icon(CondrSidebarIcon::agent(
                                                worker.clone(),
                                                status,
                                                format!(
                                                    "agent-status-{key}-{}-{}",
                                                    pane_id.as_u64(),
                                                    status.key
                                                ),
                                                format!("{agent_label}: {}", status.label),
                                            ))
                                            // What a Blocked agent waits for, or why an
                                            // Error one halted (ADR 0024, ADR 0044).
                                            .when_some(worker.detail(agent), |item, text| {
                                                item.detail(text)
                                            })
                                            .active(
                                                active_server
                                                    && self.terminal_input.target
                                                        == Some((key, pane_id)),
                                            )
                                            .disable(!connected)
                                            .context_menu(agent_menu(
                                                owner.clone(),
                                                connection,
                                                pane_id,
                                            ))
                                            .on_click(
                                                move |_, window, cx| {
                                                    let _ = agent_owner.update(cx, |this, cx| {
                                                        this.select_pane(key, pane_id, window, cx)
                                                    });
                                                },
                                            ),
                                        )
                                    })
                                    .collect::<Vec<_>>();
                                let summary = agent_status_summary(statuses);
                                let owner = owner.clone();
                                let menu_owner = owner.clone();
                                CondrSidebarTreeItem::new(
                                    format!("sidebar-workspace-{key}-{}", workspace_id.as_u64()),
                                    format!("workspace-{key}-{}", workspace_id.as_u64()),
                                    format!("workspace-label-{key}-{}", workspace_id.as_u64()),
                                    workspace_name.clone(),
                                )
                                .pinned(pinned)
                                .icon(CondrSidebarIcon::avatar(
                                    &workspace_name,
                                    &workspace.root_directory().to_string_lossy(),
                                    format!("workspace-icon-{key}-{}", workspace_id.as_u64()),
                                ))
                                // Lit beside its selected agent too: folded, the row is the only
                                // sign of which Workspace is shown.
                                .active(active_server && active_workspace == Some(workspace_id))
                                .tree_parent(
                                    format!("workspace-toggle-{key}-{}", workspace_id.as_u64()),
                                    connection
                                        .workspace_views
                                        .get(&workspace_id)
                                        .is_some_and(|view| view.sidebar_open),
                                    {
                                        let owner = owner.clone();
                                        move |cx| {
                                            let _ = owner.update(cx, |this, cx| {
                                                this.toggle_sidebar_workspace(key, workspace_id, cx)
                                            });
                                        }
                                    },
                                )
                                .children(agents)
                                .disable(!connected)
                                .when(connected, |item| {
                                    let move_owner = owner.clone();
                                    let target = DropTarget::Workspace {
                                        key,
                                        workspace_id,
                                        after: false,
                                    };
                                    item.draggable(DraggedWorkspace {
                                        key,
                                        workspace_id,
                                        name: workspace_name.clone().into(),
                                    })
                                    .drop_target(
                                        self.drop_indicator_for(target, cx),
                                        move |half, cx| {
                                            let _ = move_owner.update(cx, |this, cx| {
                                                this.set_drop_target(target, half, cx)
                                            });
                                        },
                                    )
                                })
                                .context_menu(move |menu, _, _| {
                                    let rename_owner = menu_owner.clone();
                                    let create_owner = menu_owner.clone();
                                    let open_owner = menu_owner.clone();
                                    let remove_owner = menu_owner.clone();
                                    let close_owner = menu_owner.clone();
                                    let detach_owner = menu_owner.clone();
                                    let rename_name = workspace_name.clone();
                                    let open_name = workspace_name.clone();
                                    let remove_name = workspace_name.clone();
                                    let settings_owner = menu_owner.clone();
                                    let task_owner = menu_owner.clone();
                                    let pin_owner = menu_owner.clone();
                                    let menu = menu
                                        .item(
                                            PopupMenuItem::new(t!("sidebar.workspace_menu.rename"))
                                                .icon(menu_icon(Glyph::Pencil))
                                                .disabled(!connected)
                                                .on_click(move |_, window, cx| {
                                                    let name = rename_name.clone();
                                                    let _ = rename_owner.update(cx, |this, cx| {
                                                        this.prompt_rename_workspace_on(
                                                            key,
                                                            workspace_id,
                                                            name,
                                                            window,
                                                            cx,
                                                        )
                                                    });
                                                }),
                                        )
                                        .item(pin_menu_item(pinned, connected, move |cx| {
                                            let _ = pin_owner.update(cx, |this, _| {
                                                this.send_layout_to(
                                                    key,
                                                    LayoutCommand::PinWorkspace {
                                                        workspace_id,
                                                        pinned: !pinned,
                                                    },
                                                )
                                            });
                                        }));
                                    // A repository's own Workspace and its worktrees'
                                    // (ADR 0086).
                                    let menu = if supports_worktrees || in_worktree {
                                        menu.item(
                                            PopupMenuItem::new(t!(
                                                "sidebar.workspace_menu.open_settings"
                                            ))
                                            .icon(menu_icon(Glyph::FolderCog))
                                            .disabled(!connected)
                                            .on_click(move |_, window, cx| {
                                                let _ = settings_owner.update(cx, |this, cx| {
                                                    this.open_repository_settings(
                                                        key,
                                                        workspace_id,
                                                        window,
                                                        cx,
                                                    )
                                                });
                                            }),
                                        )
                                    } else {
                                        menu
                                    };
                                    // What starts work here, and a Managed Worktree's end.
                                    let menu =
                                        if keeps_tasks || supports_worktrees || managed_worktree {
                                            menu.separator()
                                        } else {
                                            menu
                                        };
                                    let menu = if keeps_tasks {
                                        menu.item(
                                            PopupMenuItem::new(t!(
                                                "sidebar.workspace_menu.new_task"
                                            ))
                                            .icon(menu_icon(IconName::Plus))
                                            .disabled(!connected)
                                            .on_click(move |_, _, cx| {
                                                let _ = task_owner.update(cx, |this, cx| {
                                                    this.new_task_in(key, workspace_id, cx)
                                                });
                                            }),
                                        )
                                    } else {
                                        menu
                                    };
                                    let menu = if supports_worktrees {
                                        menu.item(
                                            PopupMenuItem::new(t!(
                                                "sidebar.workspace_menu.create_worktree"
                                            ))
                                            .icon(menu_icon(Glyph::GitBranchPlus))
                                            .disabled(!connected)
                                            .on_click(move |_, window, cx| {
                                                let _ = create_owner.update(cx, |this, cx| {
                                                    this.prompt_create_worktree_on(
                                                        key,
                                                        workspace_id,
                                                        None,
                                                        window,
                                                        cx,
                                                    )
                                                });
                                            }),
                                        )
                                        .item(
                                            PopupMenuItem::new(t!(
                                                "sidebar.workspace_menu.open_worktree"
                                            ))
                                            .icon(menu_icon(Glyph::FolderGit2))
                                            .disabled(!connected)
                                            .on_click(move |_, window, cx| {
                                                let name = open_name.clone();
                                                let _ = open_owner.update(cx, |this, cx| {
                                                    this.choose_worktree_on(
                                                        key,
                                                        workspace_id,
                                                        name,
                                                        window,
                                                        cx,
                                                    )
                                                });
                                            }),
                                        )
                                    } else {
                                        menu
                                    };
                                    let menu = if managed_worktree {
                                        menu.item(
                                            PopupMenuItem::new(t!(
                                                "sidebar.workspace_menu.remove_worktree"
                                            ))
                                            .icon(menu_icon(Glyph::GitBranchMinus))
                                            .disabled(!connected)
                                            .on_click(move |_, window, cx| {
                                                let name = remove_name.clone();
                                                let _ = remove_owner.update(cx, |this, cx| {
                                                    this.confirm_remove_worktree_on(
                                                        key,
                                                        workspace_id,
                                                        name,
                                                        window,
                                                        cx,
                                                    )
                                                });
                                            }),
                                        )
                                    } else {
                                        menu
                                    };
                                    // Quick actions on the Workspace's folder and branch.
                                    let copy_path = root_path.clone();
                                    let menu = menu.separator().item(
                                        PopupMenuItem::new(t!("sidebar.workspace_menu.copy_path"))
                                            .icon(menu_icon(Glyph::Copy))
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    copy_path.clone(),
                                                ));
                                            }),
                                    );
                                    let menu = if let Some(branch) = branch.clone() {
                                        menu.item(
                                            PopupMenuItem::new(t!(
                                                "sidebar.workspace_menu.copy_branch"
                                            ))
                                            .icon(menu_icon(Glyph::GitBranch))
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    branch.clone(),
                                                ));
                                            }),
                                        )
                                    } else {
                                        menu
                                    };
                                    // The root is a path on the Server's machine; only a
                                    // local one opens here.
                                    let menu = if let Some(root) = local_root.clone() {
                                        let files_owner = menu_owner.clone();
                                        menu.item(
                                            PopupMenuItem::new(files_label.clone())
                                                .icon(menu_icon(Glyph::FolderOpen))
                                                .on_click(move |_, _, cx| {
                                                    let root = root.clone();
                                                    let _ = files_owner.update(cx, |this, cx| {
                                                        let files = this.file_manager.clone();
                                                        this.spawn_launch(
                                                            t!(
                                                                "files.reveal_failed",
                                                                path = root.display()
                                                            )
                                                            .into_owned(),
                                                            move || files.open(&root),
                                                            cx,
                                                        )
                                                        .detach()
                                                    });
                                                }),
                                        )
                                    } else {
                                        menu
                                    };
                                    menu.item(
                                        PopupMenuItem::new(t!("sidebar.open_in_new_window"))
                                            .icon(menu_icon(Glyph::SquareArrowUpRight))
                                            .on_click(move |_, window, cx| {
                                                let _ = detach_owner.update(cx, |this, cx| {
                                                    this.open_in_new_window(
                                                        WindowScope::Workspace(key, workspace_id),
                                                        window,
                                                        cx,
                                                    )
                                                });
                                            }),
                                    )
                                    .separator()
                                    .item(
                                        PopupMenuItem::new(t!("sidebar.workspace_menu.close"))
                                            .icon(menu_icon(IconName::Close))
                                            .disabled(!connected)
                                            .on_click(move |_, window, cx| {
                                                let _ = close_owner.update(cx, |this, cx| {
                                                    this.close_workspace_id(
                                                        key,
                                                        workspace_id,
                                                        window,
                                                        cx,
                                                    )
                                                });
                                            }),
                                    )
                                })
                                .detail(detail)
                                .when(!summary.is_empty() || upstream.is_some(), |item| {
                                    item.suffix(move |_, cx| {
                                        workspace_suffix(&summary, upstream.as_deref(), cx)
                                    })
                                })
                                .on_click(move |_, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.select_workspace(key, workspace_id, window, cx)
                                    });
                                })
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                let select_owner = owner.clone();
                let new_workspace_owner = owner.clone();
                let server_menu_owner = owner.clone();
                let server_name = connection.label.clone();
                let status = connection.status;
                let connect_reason = connection.error.clone();
                let build_notice = connection.build_notice();
                let is_local = connection.endpoint.as_local_path().is_some();
                let new_workspace_label = connection.label.clone();
                let build_notice_shown = build_notice.is_some();
                let failed = connect_reason.is_some();
                let folded = connection.folded;
                // Folded, the heading counts what its Workspaces' rows would show.
                let device_summary = if folded {
                    let statuses = connection
                        .presented_session()
                        .into_iter()
                        .flat_map(|session| session.workspaces())
                        .filter(|workspace| scope.lists_workspace(key, workspace.id()))
                        .flat_map(|workspace| workspace.tabs())
                        .flat_map(|tab| tab.panes())
                        .filter_map(|pane| pane_sidebar_status(&connection.model, pane.id()))
                        .collect::<Vec<_>>();
                    agent_status_summary(statuses)
                } else {
                    Vec::new()
                };
                let fold_owner = owner.clone();
                let (details, now) = (&connection.details, Instant::now());
                let card = LinkText::of(&connection.endpoint, &details.link, now)
                    .filter(|_| connected)
                    .map(|link| DeviceCard {
                        key,
                        name: connection.label.clone().into(),
                        link,
                        machine: MachineText::of(&details.machine, now),
                        build: connection.server_build.clone(),
                        refresh: {
                            let owner = owner.clone();
                            Rc::new(move |cx| {
                                let _ = owner.update(cx, |this, cx| this.refresh_details(key, cx));
                            })
                        },
                    });
                CondrSidebarSection::new(
                    connection.label.clone(),
                    format!("server-heading-{key}"),
                    move |_, cx| {
                        let owner = new_workspace_owner.clone();
                        let tooltip = t!("sidebar.new_workspace_on", device = new_workspace_label);
                        h_flex()
                            .gap_1()
                            .items_center()
                            .children(device_mark(
                                key,
                                status,
                                build_notice.clone(),
                                connect_reason.clone(),
                                owner.clone(),
                                cx,
                            ))
                            .child(
                                Button::new(("new-workspace", key))
                                    .debug_selector(move || format!("new-workspace-server-{key}"))
                                    .ghost()
                                    .small()
                                    .icon(Icon::new(CondrIconName::FolderPlus))
                                    .tooltip(tooltip)
                                    .disabled(!connected)
                                    .on_click(move |_, window, cx| {
                                        cx.stop_propagation();
                                        let _ = owner.update(cx, |this, cx| {
                                            this.open_new_workspace(key, None, window, cx)
                                        });
                                    }),
                            )
                            .into_any_element()
                    },
                    workspaces,
                )
                .foldable(folded, format!("device-fold-{key}"), move |_, _, cx| {
                    let _ = fold_owner.update(cx, |this, cx| this.toggle_device_fold(key, cx));
                })
                .status(move |_, cx| {
                    device_status(key, is_local, status, build_notice_shown, failed, cx)
                })
                .summary(device_summary)
                .card(card)
                // Selected as a Workspace row is: lit while it holds the shown Workspace.
                .active(active_server)
                .draggable(DraggedServer {
                    key,
                    name: connection.label.clone().into(),
                })
                .drop_target(self.drop_indicator_for(server_target, cx), {
                    let move_owner = owner.clone();
                    move |half, cx| {
                        let _ = move_owner
                            .update(cx, |this, cx| this.set_drop_target(server_target, half, cx));
                    }
                })
                .on_drop({
                    let drop_owner = owner.clone();
                    move |dragged, _, cx| {
                        let _ = drop_owner.update(cx, |this, cx| {
                            let after = this.take_drop_after(server_target);
                            this.move_server(dragged.key, key, after, cx);
                            cx.notify();
                        });
                    }
                })
                .on_workspace_drop({
                    let drop_owner = owner.clone();
                    move |dragged, _, cx| {
                        let _ = drop_owner.update(cx, |this, _| this.drop_workspace(dragged));
                    }
                })
                .context_menu(move |menu, _, _| {
                    let edit_owner = server_menu_owner.clone();
                    let connection_owner = server_menu_owner.clone();
                    let delete_owner = server_menu_owner.clone();
                    let detach_owner = server_menu_owner.clone();
                    let delete_name = server_name.clone();
                    let (connection_label, connection_icon, connection_disabled) = match status {
                        ConnectionStatus::Connected => {
                            (t!("sidebar.device_menu.disconnect"), Glyph::Unplug, false)
                        }
                        ConnectionStatus::Disconnected => {
                            (t!("sidebar.device_menu.connect"), Glyph::Plug, false)
                        }
                        ConnectionStatus::Connecting => {
                            (t!("sidebar.device_menu.connecting"), Glyph::Plug, true)
                        }
                    };
                    // The Local Server is this machine's own: nothing to edit, nothing to
                    // delete, only its connection to toggle.
                    let menu = if is_local {
                        menu
                    } else {
                        menu.item(
                            PopupMenuItem::new(t!("sidebar.device_menu.edit"))
                                .icon(menu_icon(Glyph::Pencil))
                                .on_click(move |_, window, cx| {
                                    let _ = edit_owner.update(cx, |this, cx| {
                                        this.prompt_edit_server_on(key, window, cx)
                                    });
                                }),
                        )
                    };
                    let menu = menu
                        .item(
                            PopupMenuItem::new(connection_label)
                                .icon(menu_icon(connection_icon))
                                .disabled(connection_disabled)
                                .on_click(move |_, window, cx| {
                                    let _ = connection_owner.update(cx, |this, cx| {
                                        match status {
                                            ConnectionStatus::Connected => {
                                                this.set_auto_connect(key, false, cx);
                                                if this.disconnect_server(key) {
                                                    this.refresh_target_pane(
                                                        this.input_connection(),
                                                    );
                                                    this.rebuild_dock(window, cx);
                                                }
                                            }
                                            ConnectionStatus::Disconnected => {
                                                this.connect_server(key, window, cx);
                                            }
                                            ConnectionStatus::Connecting => {}
                                        }
                                        cx.notify();
                                    });
                                }),
                        )
                        .item(
                            PopupMenuItem::new(t!("sidebar.open_in_new_window"))
                                .icon(menu_icon(Glyph::SquareArrowUpRight))
                                .on_click(move |_, window, cx| {
                                    let _ = detach_owner.update(cx, |this, cx| {
                                        this.open_in_new_window(
                                            WindowScope::Device(key),
                                            window,
                                            cx,
                                        )
                                    });
                                }),
                        );
                    if is_local {
                        menu
                    } else {
                        menu.separator().item(
                            PopupMenuItem::new(t!("sidebar.device_menu.delete"))
                                .icon(menu_icon(Glyph::Trash))
                                .on_click(move |_, window, cx| {
                                    let name = delete_name.clone();
                                    let _ = delete_owner.update(cx, |this, cx| {
                                        this.confirm_delete_server_on(key, name, window, cx)
                                    });
                                }),
                        )
                    }
                })
                // A click on the selected Device folds it, as on a selected Workspace; on any
                // other it only selects, so switching never folds.
                .on_click(move |_, window, cx| {
                    let _ = select_owner.update(cx, |this, cx| {
                        if active_server {
                            this.toggle_device_fold(key, cx);
                        } else {
                            this.select_server(key, window, cx);
                        }
                    });
                })
            });

        let add_owner = cx.weak_entity();
        let settings_owner = cx.weak_entity();
        let keep_awake_owner = cx.weak_entity();
        Sidebar::new("condr-sidebar")
            .collapsible(SidebarCollapsible::None)
            .w_full()
            .when_some(page_entries, |this, entries| this.header(entries))
            // Every Blocked agent on every Device, first (ADR 0024); absent when none.
            .children((!needs_you.is_empty()).then(|| {
                CondrSidebarSection::new(
                    t!("sidebar.needs_you"),
                    "needs-you-heading",
                    |_, _| div().into_any_element(),
                    needs_you,
                )
            }))
            .children(items)
            // The Agents section sits above the buttons, as VS Code's Outline sits under its
            // Explorer (ADR 0067). The app name lives in the title bar; the keep-awake toggle
            // sits at the bottom left, the actions at the bottom right, Connect Remote Device
            // left of Settings. Reconnect is the `ReconnectServer` action; it has no button.
            .footer(
                v_flex().w_full().child(agents).child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .gap_1()
                        .child(power::keep_awake_button(
                            self.keep_awake,
                            keep_awake_owner,
                            cx,
                        ))
                        .child(div().flex_1())
                        .child(
                            Button::new("add-server")
                                .debug_selector(|| "add-server".into())
                                .ghost()
                                .small()
                                .icon(Icon::new(CondrIconName::ServerPlus))
                                .tooltip(t!("sidebar.connect_remote_device"))
                                .accessibility_label(t!("sidebar.connect_remote_device"))
                                .on_click(move |_, window, cx| {
                                    let _ = add_owner.update(cx, |this, cx| {
                                        this.open_add_device(None, window, cx)
                                    });
                                }),
                        )
                        .child(self.settings_button(settings_owner, cx)),
                ),
            )
            .into_any_element()
    }

    /// Carries a dot while the update check has found a newer build and Settings has not
    /// been opened since (ADR 0029); the About page says which.
    fn settings_button(&self, owner: WeakEntity<Self>, cx: &App) -> AnyElement {
        let update = self.updates.pending();
        let button = Button::new("open-settings")
            .debug_selector(|| "open-settings".into())
            .ghost()
            .small()
            .icon(IconName::Settings)
            .tooltip_with_action(
                t!("sidebar.settings"),
                &OpenSettings,
                Some(SHORTCUT_CONTEXT),
            )
            .accessibility_label(if update {
                t!("sidebar.settings_update_available")
            } else {
                t!("sidebar.settings")
            })
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| this.open_settings(window, cx));
            });
        if !update {
            return button.into_any_element();
        }
        Badge::new()
            .dot()
            .color(cx.theme().danger)
            .child(button)
            .into_any_element()
    }

    /// One row per Blocked or Error agent across all connections: its mark, the
    /// Workspace (and the Device once there is more than one), and what it waits for or
    /// why it halted. A click lands in the Pane, as the OS notification's click does.
    fn needs_you_items(
        &self,
        view: &WindowView,
        cx: &mut Context<Self>,
    ) -> Vec<CondrSidebarTreeItem> {
        let owner = cx.weak_entity();
        let several_devices = self.connections.len() > 1;
        let mut items = Vec::new();
        for connection in &self.connections {
            let key = connection.key;
            if connection.presented_session().is_none() {
                continue;
            }
            for (workspace, pane_id, agent) in connection.model.agents_needing_you() {
                if !view.scope.lists_workspace(key, workspace.id()) {
                    continue;
                }
                let status = agent_sidebar_status(
                    connection
                        .model
                        .agent_display_state(pane_id)
                        .unwrap_or(AgentDisplayState::Blocked),
                );
                let worker = Worker::in_pane(&connection.model, pane_id, agent.kind);
                // A group chat is known by its Team.
                let name = match &worker {
                    Worker::Agent(_) => workspace.name(),
                    Worker::Team(team) => team,
                };
                let label = if several_devices {
                    format!("{name} · {}", connection.label)
                } else {
                    name.to_owned()
                };
                let owner = owner.clone();
                items.push(
                    CondrSidebarTreeItem::new(
                        format!("needs-you-{key}-{}", pane_id.as_u64()),
                        format!("needs-you-{key}-{}", pane_id.as_u64()),
                        format!("needs-you-label-{key}-{}", pane_id.as_u64()),
                        label,
                    )
                    .when_some(worker.detail(agent), |item, text| item.detail(text))
                    .icon(CondrSidebarIcon::agent(
                        worker.clone(),
                        status,
                        format!("needs-you-status-{key}-{}", pane_id.as_u64()),
                        format!("{}: {}", worker.name(), status.label),
                    ))
                    .disable(!connection.can_mutate())
                    .on_click(move |_, window, cx| {
                        let _ =
                            owner.update(cx, |this, cx| this.select_pane(key, pane_id, window, cx));
                    }),
                );
            }
        }
        items
    }

    fn render_collapsed_sidebar(&self, view: &WindowView, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.weak_entity();
        let shown = self.sidebar_entries;
        let main = view.scope == WindowScope::Main;
        let mut avatars = Vec::new();
        for connection in &self.connections {
            let connection_key = connection.key;
            let Some(session) = connection.presented_session() else {
                continue;
            };
            let active_workspace = self.presented_workspace_id(connection.key, session);
            for workspace in session.workspaces() {
                let workspace_id = workspace.id();
                if !view.scope.lists_workspace(connection_key, workspace_id) {
                    continue;
                }
                let active = view.page == ContentPage::Workspace
                    && connection.key == self.presented_key(view)
                    && active_workspace == Some(workspace_id);
                let workspace_name = workspace.name().to_owned();
                let icon = CondrSidebarIcon::avatar(
                    &workspace_name,
                    &workspace.root_directory().to_string_lossy(),
                    format!(
                        "collapsed-workspace-icon-{}-{}",
                        connection_key,
                        workspace_id.as_u64()
                    ),
                );
                let item_owner = owner.clone();
                let button = Button::new(format!(
                    "collapsed-workspace-{}-{}",
                    connection_key,
                    workspace_id.as_u64()
                ))
                .debug_selector(move || {
                    format!(
                        "collapsed-workspace-{}-{}",
                        connection_key,
                        workspace_id.as_u64()
                    )
                })
                .ghost()
                .small()
                .tooltip(workspace_name.clone())
                .when(active, |this| {
                    this.bg(cx.theme().sidebar_accent)
                        .text_color(cx.theme().sidebar_accent_foreground)
                })
                .on_click(move |_, window, cx| {
                    let _ = item_owner.update(cx, |this, cx| {
                        this.select_workspace(connection_key, workspace_id, window, cx)
                    });
                })
                .child(icon.render(cx));
                avatars.push(button.into_any_element());
            }
        }
        v_flex()
            .size_full()
            .items_center()
            .gap_1()
            .pt_2()
            .bg(cx.theme().tokens.sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .when(shown.search, |this| {
                this.child(self.render_collapsed_search_entry(cx))
            })
            .when(main && shown.tasks, |this| {
                this.child(self.render_collapsed_tasks_entry(view.page == ContentPage::Tasks, cx))
            })
            .when(main && shown.experts, |this| {
                this.child(
                    self.render_collapsed_experts_entry(view.page == ContentPage::Experts, cx),
                )
            })
            .when(shown.ports && self.shows_ports(view.scope), |this| {
                this.child(self.render_collapsed_ports_entry(view, cx))
            })
            .children(avatars)
            .into_any_element()
    }
}

#[cfg(test)]
mod device_mark_tests {
    // Not `use super::*`: it would glob in `gpui_kit::test` and shadow the built-in attribute.
    use super::{ConnectionStatus, device_mark};
    use gpui_kit::WeakEntity;

    #[cfg(feature = "test-support")]
    #[gpui_kit::test]
    fn a_device_marks_only_something_to_act_on(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let mark = |status, notice: Option<&str>, failure: Option<&str>| {
                device_mark(
                    1,
                    status,
                    notice.map(str::to_owned),
                    failure.map(str::to_owned),
                    WeakEntity::new_invalid(),
                    cx,
                )
                .is_some()
            };
            assert!(mark(
                ConnectionStatus::Connected,
                Some("another build"),
                None
            ));
            assert!(mark(ConnectionStatus::Disconnected, None, Some("refused")));
            assert!(!mark(ConnectionStatus::Connected, None, None));
            assert!(!mark(ConnectionStatus::Disconnected, None, None));
            assert!(!mark(ConnectionStatus::Connecting, None, Some("refused")));
        });
    }
}
