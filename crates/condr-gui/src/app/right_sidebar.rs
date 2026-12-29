//! The right sidebar (ADR 0017, ADR 0018, ADR 0046): the presented Workspace's Files,
//! Changes and Git History, one view at a time, remembered per Workspace (ADR 0023). Each view
//! is its own module; this one holds what they share: whether the sidebar is open, which
//! view it shows, its width, header and Refresh.

mod change_tree;
mod changes;
mod entries;
mod files;
mod git_history;

use super::*;
use crate::widgets::icons::CondrIconName;
use crate::widgets::placeholders::empty_state;
use crate::widgets::sidebar_list::sidebar_list;
use condr_core::protocol::{Failure, FilesRequest, RefreshWorkspace, kind};
use rust_i18n::t;
use std::borrow::Cow;

pub(super) use change_tree::{
    TreeRow, directory_row, file_row, tree_actions, tree_directories, tree_rows,
};
pub(super) use changes::*;
pub(super) use entries::*;
pub(super) use files::*;
pub(super) use git_history::*;

/// What the right sidebar shows, one at a time, each opened by its button in the strip
/// (ADR 0076); remembered per Workspace (ADR 0023).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum RightSidebarView {
    #[default]
    Changes,
    Files,
    /// The commits reachable from `HEAD` (ADR 0046).
    GitHistory,
}

pub(super) const INITIAL_RIGHT_SIDEBAR_WIDTH: Pixels = px(320.);

pub(super) const MIN_RIGHT_SIDEBAR_WIDTH: Pixels = px(200.);

pub(super) const MAX_RIGHT_SIDEBAR_WIDTH: Pixels = px(480.);

impl RightSidebarView {
    /// Its button in the strip: the id tests find it by, its icon and its name.
    fn button(self) -> (&'static str, Icon, Cow<'static, str>) {
        match self {
            Self::Files => (
                "right-sidebar-files",
                Icon::new(Glyph::FolderTree),
                t!("right_sidebar.files"),
            ),
            Self::Changes => (
                "right-sidebar-changes",
                Icon::new(Glyph::GitCommitHorizontal),
                t!("right_sidebar.changes"),
            ),
            Self::GitHistory => (
                "right-sidebar-git-history",
                Icon::new(CondrIconName::GitBranch),
                t!("right_sidebar.git_history"),
            ),
        }
    }
}

/// The strip of view buttons along the window's right edge (ADR 0076): a medium button and
/// the gutter either side of it.
pub(super) const RIGHT_SIDEBAR_STRIP_WIDTH: Rems = rems(2.5);

/// Dragging the right sidebar's left edge resizes it.
pub(super) struct DraggedRightSidebar;

/// What a window shows of its Workspace's right sidebar.
pub(super) struct ShownRightSidebar {
    pub(super) key: ConnectionKey,
    pub(super) workspace_id: WorkspaceId,
    /// The view the sidebar shows, or opens on while it is closed.
    pub(super) view: RightSidebarView,
    pub(super) open: bool,
    /// The Server serves Git History for this Workspace (ADR 0046).
    pub(super) git_history: bool,
}

/// The open right sidebar's body as a view of its own, cached as the left sidebar is: a
/// terminal frame re-renders `Condr` without building its lists again, which happens only
/// when `Condr` notifies.
pub(super) struct RightSidebar {
    owner: WeakEntity<Condr>,
    /// This window's Files tree, which Locate in Files scrolls (ADR 0102).
    files_scroll: ScrollHandle,
    _owner_changed: Subscription,
}

impl RightSidebar {
    pub(super) fn new(owner: &Entity<Condr>, cx: &mut Context<Self>) -> Self {
        Self {
            owner: owner.downgrade(),
            files_scroll: ScrollHandle::default(),
            // Everything the sidebar shows lives on `Condr`, which notifies when it changes.
            _owner_changed: cx.observe(owner, |_, _, cx| cx.notify()),
        }
    }
}

impl Render for RightSidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let files_scroll = self.files_scroll.clone();
        self.owner
            .update(cx, |condr, cx| {
                // A detached window being closed draws once more after its view went back.
                if !condr.owns_window(window) {
                    return None;
                }
                let condr = &*condr;
                let view = condr.window_view(window);
                let shown = condr.shown_right_sidebar(view)?;
                Some(condr.render_right_sidebar(view, &shown, &files_scroll, cx))
            })
            .ok()
            .flatten()
            .unwrap_or_else(|| div().into_any_element())
    }
}

/// What this Client keeps inside each Workspace's right sidebar, retained against the
/// authoritative structure. Whether it is open, the view it shows and what Changes
/// compare against are the Workspace's view (`WorkspaceView`); a Workspace outside any
/// repository opens on Files (ADR 0018).
#[derive(Default)]
pub(super) struct RightSidebarState {
    /// Refreshes the user asked for and the Server has not answered yet (ADR 0046), each
    /// with the timer that gives up on it.
    pub(super) refreshing: HashMap<(ConnectionKey, WorkspaceId), Task<()>>,
    /// The terminal Tab each Workspace presented last: where "Insert Path into Terminal"
    /// sends its text once a viewer Tab has taken the Workspace's active slot.
    pub(super) last_presented_tabs: HashMap<(ConnectionKey, WorkspaceId), TabId>,
    /// Creates, renames and deletes in flight, by connection and request.
    pub(super) entry_requests: HashMap<(ConnectionKey, u64), EntryRequest>,
    pub(super) changes: ChangesState,
    pub(super) files: FilesTreeState,
    pub(super) git_history: GitHistoryState,
}

impl RightSidebarState {
    /// Forgets what `key`'s closed Workspaces and Tabs left behind; `None` is a connection
    /// gone, which leaves nothing of `key`.
    pub(super) fn retain_session(&mut self, key: ConnectionKey, session: Option<&Session>) {
        let workspace_live = |connection_key: ConnectionKey, id: WorkspaceId| {
            connection_key != key || session.is_some_and(|session| session.workspace(id).is_some())
        };
        self.last_presented_tabs.retain(|(connection, id), tab_id| {
            workspace_live(*connection, *id)
                && (*connection != key
                    || session.is_some_and(|session| {
                        session
                            .workspace(*id)
                            .and_then(|workspace| workspace.tab(*tab_id))
                            .is_some()
                    }))
        });
        self.changes
            .collapsed_dirs
            .retain(|(connection, id, _, _)| workspace_live(*connection, *id));
        self.files
            .expanded_dirs
            .retain(|(connection, id, _)| workspace_live(*connection, *id));
        self.git_history
            .selected_commits
            .retain(|(connection, id), _| workspace_live(*connection, *id));
        self.git_history
            .repositories
            .retain(|(connection, id), _| workspace_live(*connection, *id));
        self.git_history
            .collapsed_dirs
            .retain(|(connection, id, _)| workspace_live(*connection, *id));
        self.files
            .located
            .retain(|(connection, id), _| workspace_live(*connection, *id));
    }
}

impl Condr {
    /// Each Workspace keeps its own right sidebar: opening it here leaves the others
    /// closed, and coming back finds it the way it was left.
    pub(super) fn toggle_right_sidebar(&mut self, cx: &mut Context<Self>) {
        let Some((key, workspace_id)) = self.presented_workspace() else {
            return;
        };
        if !self.draws_workspace(self.active_view()) {
            return;
        }
        let Some(view) = self.workspace_view_mut(key, workspace_id) else {
            return;
        };
        view.right_sidebar_open = !view.right_sidebar_open;
        self.schedule_state_save(cx);
        cx.notify();
    }

    /// What `view`'s window shows of the right sidebar. A window draws the right sidebar of
    /// the Workspace page it draws; a Tab window, Tasks and the other pages have none.
    pub(super) fn shown_right_sidebar(&self, view: &WindowView) -> Option<ShownRightSidebar> {
        if view.page != ContentPage::Workspace
            || matches!(view.scope, WindowScope::Tab(..) | WindowScope::Tasks)
            || !self.draws_workspace(view)
        {
            return None;
        }
        let (key, workspace_id) = self.presented_workspace_in(view)?;
        let git = self
            .connection(key)?
            .model
            .workspace_git()
            .get(&workspace_id);
        // A Server that sends `head` serves Git History (ADR 0046).
        let git_history = git
            .and_then(|git| git.repositories.first())
            .is_some_and(|repository| repository.head.is_some());
        let shown = match self.right_sidebar_view_for(key, workspace_id, git.is_some()) {
            RightSidebarView::GitHistory if !git_history => RightSidebarView::Changes,
            shown => shown,
        };
        Some(ShownRightSidebar {
            key,
            workspace_id,
            view: shown,
            open: self
                .workspace_view(key, workspace_id)
                .is_some_and(|view| view.right_sidebar_open),
            git_history,
        })
    }

    /// The user's pick for this Workspace; a Workspace outside any repository opens on
    /// Files, since its Changes view has nothing to show (ADR 0018).
    fn right_sidebar_view_for(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        in_repository: bool,
    ) -> RightSidebarView {
        self.workspace_view(key, workspace_id)
            .and_then(|view| view.right_sidebar_view)
            .unwrap_or(if in_repository {
                RightSidebarView::Changes
            } else {
                RightSidebarView::Files
            })
    }

    /// A button of the strip: opens the sidebar on its view, or closes the sidebar when
    /// that view is the one `selected` says it shows.
    fn click_right_sidebar_view(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        view: RightSidebarView,
        selected: Option<RightSidebarView>,
        cx: &mut Context<Self>,
    ) {
        let Some(shown) = self.workspace_view_mut(key, workspace_id) else {
            return;
        };
        if selected == Some(view) {
            shown.right_sidebar_open = false;
        } else {
            shown.right_sidebar_open = true;
            shown.right_sidebar_view = Some(view);
        }
        self.schedule_state_save(cx);
        cx.notify();
    }

    /// The strip along the window's right edge (ADR 0076): a button per view, the one shown
    /// selected while the sidebar is open. Git History has a button only where the Server
    /// serves it.
    pub(super) fn render_right_sidebar_strip(
        &self,
        shown: &ShownRightSidebar,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let owner = cx.weak_entity();
        let (key, workspace_id) = (shown.key, shown.workspace_id);
        let selected = shown.open.then_some(shown.view);
        let button = |view: RightSidebarView| {
            let (id, icon, label) = view.button();
            let owner = owner.clone();
            Button::new(id)
                .debug_selector(move || id.into())
                .ghost()
                .icon(icon)
                .selected(selected == Some(view))
                .tooltip(label.clone())
                .accessibility_label(label)
                .on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        this.click_right_sidebar_view(key, workspace_id, view, selected, cx);
                    });
                })
        };
        v_flex()
            .debug_selector(|| "right-sidebar-strip".into())
            .flex_none()
            .w(RIGHT_SIDEBAR_STRIP_WIDTH)
            .h_full()
            .items_center()
            .gap_1()
            // The first button sits where a title bar centres its own: on macOS the strip
            // reaches the window's top, beside the title bar.
            .pt((workspace_title_bar_height(cx) - theme.font_size * 2.) / 2.)
            .bg(theme.sidebar)
            .border_l_1()
            .border_color(theme.sidebar_border)
            .child(button(RightSidebarView::Files))
            .child(button(RightSidebarView::Changes))
            .when(shown.git_history, |this| {
                this.child(button(RightSidebarView::GitHistory))
            })
            .into_any_element()
    }

    /// The open sidebar's header, in the title bar above it (ADR 0076): the view's name,
    /// Changes with its count, and Refresh at the far end.
    pub(super) fn render_right_sidebar_header(
        &self,
        shown: &ShownRightSidebar,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (key, workspace_id) = (shown.key, shown.workspace_id);
        let title = match shown.view {
            RightSidebarView::Changes => self
                .connection(key)
                .and_then(|connection| connection.model.workspace_git().get(&workspace_id))
                .map_or_else(
                    || t!("right_sidebar.changes"),
                    |git| {
                        let against = self.workspace_diff_base(key, workspace_id);
                        let count = shown_entries(git, against).count();
                        t!("right_sidebar.changes_count", count = count)
                    },
                ),
            view => view.button().2,
        };
        let owner = cx.weak_entity();
        let theme = cx.theme();
        let content = h_flex()
            .size_full()
            .pl_3()
            .pr_2()
            .gap_2()
            .items_center()
            .child(div().flex_1().min_w_0().truncate().child(title))
            .when(shown.view == RightSidebarView::GitHistory, |this| {
                let owner = owner.clone();
                this.child(
                    Button::new("right-sidebar-git-graph")
                        .debug_selector(|| "right-sidebar-git-graph".into())
                        .ghost()
                        .small()
                        .icon(Icon::new(Glyph::GitGraph))
                        .tooltip(t!("right_sidebar.open_git_graph"))
                        .accessibility_label(t!("right_sidebar.open_git_graph"))
                        // Inside the title bar an unclaimed press starts a window move.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.open_git_graph(key, workspace_id, window, cx);
                            });
                        }),
                )
            })
            .child(
                Button::new("right-sidebar-refresh")
                    .debug_selector(|| "right-sidebar-refresh".into())
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::RefreshCw))
                    .tooltip(t!("right_sidebar.refresh"))
                    .accessibility_label(t!("right_sidebar.refresh"))
                    .loading(
                        self.right_sidebar
                            .refreshing
                            .contains_key(&(key, workspace_id)),
                    )
                    // Inside the title bar an unclaimed press starts a window move on Windows.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.refresh_workspace(key, workspace_id, cx);
                        });
                    }),
            );
        div()
            .debug_selector(|| "right-sidebar-header".into())
            .flex_1()
            .min_w_0()
            // Shutting, it narrows to nothing in step with the column: its padding is on
            // the content inside, which is cut off rather than holding it open.
            .overflow_hidden()
            .h_full()
            .bg(theme.sidebar)
            .text_color(theme.sidebar_foreground)
            .border_l_1()
            .border_color(theme.sidebar_border)
            .child(content)
            .into_any_element()
    }

    /// The open sidebar's body below its header: the view `shown` names, and the transfers
    /// in flight at its foot. `files_scroll` is the window's Files tree's.
    pub(super) fn render_right_sidebar(
        &self,
        view: &WindowView,
        shown: &ShownRightSidebar,
        files_scroll: &ScrollHandle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(feature = "test-support")]
        self.right_sidebar_render_count
            .set(self.right_sidebar_render_count.get() + 1);
        let theme = cx.theme();
        let column = v_flex()
            .debug_selector(|| "condr-right-sidebar".into())
            .size_full()
            .bg(theme.sidebar)
            .text_color(theme.sidebar_foreground)
            .border_l_1()
            .border_color(theme.sidebar_border);
        let (key, workspace_id) = (shown.key, shown.workspace_id);
        let Some((session, presented_tab)) = self
            .presented_in(view)
            .map(|(_, session, _, presented_tab)| (session, Some(presented_tab)))
        else {
            return column.into_any_element();
        };
        let Some(workspace) = session.workspace(workspace_id) else {
            return column.into_any_element();
        };
        // The file a viewer Pane of the presented Tab shows (ADR 0078).
        let shown_path = |kind| {
            session
                .viewer_pane(workspace_id, kind)
                .filter(|(tab, _)| presented_tab == Some(tab.id()))
                .and_then(|(_, pane)| {
                    pane.viewer()?
                        .path()
                        .map(RelativePath::to_relative_path_buf)
                })
        };
        let shown_diff = shown_path(ViewerKind::Diff);
        let shown_file = shown_path(ViewerKind::File);
        let git = self
            .connection(key)
            .and_then(|connection| connection.model.workspace_git().get(&workspace_id));
        let body = match shown.view {
            RightSidebarView::Files => {
                self.render_files_list(key, workspace_id, shown_file.as_deref(), files_scroll, cx)
            }
            RightSidebarView::Changes => match git {
                Some(git) => {
                    let against = self.workspace_diff_base(key, workspace_id);
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(self.render_changes_comparison(key, workspace_id, git, against, cx))
                        .child(self.render_changes_list(
                            key,
                            workspace_id,
                            git,
                            against,
                            shown_diff,
                            cx,
                        ))
                        .into_any_element()
                }
                None => empty_state(
                    t!("changes.not_a_repository", workspace = workspace.name()),
                    cx,
                ),
            },
            RightSidebarView::GitHistory => v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .children(git.map(|git| self.render_git_history_head(key, workspace_id, git, cx)))
                .child(self.render_git_history(key, workspace_id, shown_diff.as_deref(), cx))
                .into_any_element(),
        };
        column
            .child(body)
            .children(self.render_transfer_strip(key, workspace_id, cx))
            .into_any_element()
    }

    /// The sidebar's refresh button (ADR 0046): asks the Server to rescan the Workspace,
    /// for when its watcher missed something. The button spins until the scan's
    /// `WorkspaceFilesChanged` arrives or its failure is answered, and at most five
    /// seconds: a Server up to 0.3.5 never says that a scan failed, compat(0.3.5).
    fn refresh_workspace(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        if connection.status != ConnectionStatus::Connected
            || connection
                .outbox
                .call(FilesRequest::RefreshWorkspace(RefreshWorkspace {
                    workspace_id,
                }))
                .is_none()
        {
            return;
        }
        let timeout = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(5))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.right_sidebar.refreshing.remove(&(key, workspace_id));
                cx.notify();
            });
        });
        self.right_sidebar
            .refreshing
            .insert((key, workspace_id), timeout);
        self.reload_git_history(key, workspace_id);
        self.reload_git_graph(key, workspace_id);
        cx.notify();
    }

    /// A failed refresh ends its spinner and says why, unless its Workspace was closed
    /// meanwhile; one that succeeded has ended it with its `WorkspaceFilesChanged`. Says
    /// whether the window redraws.
    pub(super) fn refresh_answered(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        outcome: Result<(), Failure>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Err(failure) = outcome else {
            return false;
        };
        self.right_sidebar.refreshing.remove(&(key, workspace_id));
        if !failure.is(kind::WORKSPACE_NOT_FOUND) {
            self.report_error(failure.message, cx);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::RightSidebarState;
    use condr_core::Session;

    #[test]
    fn closing_workspace_clears_its_view_without_touching_another_device() {
        let mut session = Session::new();
        session.create_workspace(std::env::temp_dir()).unwrap();
        let workspace = &session.workspaces()[0];
        let id = workspace.id();
        let tab = workspace.tabs()[0].id();
        let mut state = RightSidebarState::default();
        for key in [1, 2] {
            state.files.expanded_dirs.insert((key, id, "src".into()));
            state.last_presented_tabs.insert((key, id), tab);
        }
        state.retain_session(1, Some(&session));
        assert!(
            state.files.expanded_dirs.contains(&(1, id, "src".into())),
            "reconnect keeps live view choices"
        );
        session.close_workspace(id).unwrap();
        state.retain_session(1, Some(&session));
        assert!(!state.files.expanded_dirs.contains(&(1, id, "src".into())));
        assert!(!state.last_presented_tabs.contains_key(&(1, id)));
        assert!(state.files.expanded_dirs.contains(&(2, id, "src".into())));
        assert!(state.last_presented_tabs.contains_key(&(2, id)));
        state.retain_session(2, None);
        assert!(state.files.expanded_dirs.is_empty());
        assert!(state.last_presented_tabs.is_empty());
    }
}
