use super::chat::group::{ClosedGroup, lost_with};
use super::*;
use crate::widgets::dialogs::{DangerConfirm, confirm_danger};
use rust_i18n::t;
use std::borrow::Cow;

impl Condr {
    /// Points the keyboard at the Session's focus in the active window's Tab, when that
    /// window presents connection `key`, and marks that Pane seen, since the person looks
    /// at it. It runs whenever the structure may have moved that Pane: a `LayoutChanged`
    /// or `LayoutApplied`, a Bootstrap, another Device or Workspace shown. Tasks shows no
    /// Tab: there the keyboard's Pane is the selected card's while its terminal holds the
    /// keyboard, and nothing hidden is marked seen (ADR 0068, ADR 0069).
    pub(super) fn refresh_target_pane(&mut self, key: ConnectionKey) {
        if self.in_tasks_mode(self.active_view()) {
            self.terminal_input.target = self.tasks_keyboard_pane();
            return;
        }
        if key == self.input_connection() {
            let target = self.view_focused_pane(self.active_view());
            self.terminal_input.target = target.map(|pane_id| (key, pane_id));
            if let Some(pane_id) = target {
                self.mark_pane_seen(key, pane_id);
            }
        }
    }

    pub(super) fn prune_dock_cache(&mut self, key: ConnectionKey, cx: &mut App) {
        let Some(session) = self
            .connections
            .iter()
            .find(|connection| connection.key == key)
            .and_then(ServerConnection::session)
        else {
            return;
        };
        // A Pane switched between a Chat and a terminal keeps its ID (ADR 0115), so its Tab's
        // layout is the one the Dock holds: it is given the other panel all the same.
        for tab in session.workspaces().iter().flat_map(|w| w.tabs()) {
            for pane in tab.panes() {
                let pane_key = (key, pane.id());
                let switched = if pane.is_terminal() {
                    self.viewer_panels.remove(&pane_key).is_some()
                } else {
                    self.panels.remove(&pane_key).is_some()
                };
                if !switched {
                    continue;
                }
                if let Some(surface) = self.dock_surfaces.get_mut(&DockSurfaceKey {
                    connection_key: key,
                    tab_id: tab.id(),
                }) {
                    surface.installed = None;
                }
                for view in &mut self.windows {
                    view.tasks.dock.take_if(|dock| dock.pane == pane_key);
                }
            }
        }
        let tab_ids = session
            .workspaces()
            .iter()
            .flat_map(|workspace| workspace.tabs())
            .map(|tab| tab.id())
            .collect::<HashSet<_>>();
        let pane_ids = session
            .workspaces()
            .iter()
            .flat_map(|workspace| workspace.tabs())
            .flat_map(|tab| tab.panes())
            .map(|pane| pane.id())
            .collect::<HashSet<_>>();
        self.prune_workspace_views(key, cx);

        self.retain_dock_cache(key, &tab_ids, &pane_ids);
        self.prune_chats(key);
        self.close_windows_without_units(key, cx);
    }

    /// The user selected this Pane: a Done it shows is seen, unless it was marked unread
    /// here and nothing else was looked at since (ADR 0118).
    pub(super) fn mark_pane_seen(&mut self, key: ConnectionKey, pane_id: PaneId) {
        if self.terminal_input.kept_unread == Some((key, pane_id)) {
            return;
        }
        self.terminal_input.kept_unread = None;
        if let Some(connection) = self.connection_mut(key) {
            connection.model.mark_seen(pane_id);
            connection.agents.read(&mut connection.outbox, pane_id);
        }
    }

    /// Marks a finished Agent unread; the Server's event shows it (ADR 0118).
    pub(super) fn mark_agent_unread(&mut self, key: ConnectionKey, pane_id: PaneId) {
        if self.terminal_input.target == Some((key, pane_id)) {
            self.terminal_input.kept_unread = Some((key, pane_id));
        }
        if let Some(connection) = self.connection_mut(key) {
            connection
                .agents
                .mark_unread(&mut connection.outbox, pane_id);
        }
    }

    pub(super) fn clear_pane_attention(&mut self, key: ConnectionKey, pane_id: PaneId) -> bool {
        self.connection_mut(key)
            .is_some_and(|connection| connection.model.clear_attention(pane_id))
    }

    pub(super) fn select_server(
        &mut self,
        key: ConnectionKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Choosing a Device shows the Workspace, whatever page covered it.
        self.show_page(ContentPage::Workspace, window, cx);
        // A Device window shows its own Device whatever its rows say.
        if self.connection(key).is_none() || !self.is_main(window) || self.active_connection == key
        {
            return;
        }
        self.active_connection = key;
        self.refresh_target_pane(key);
        self.rebuild_dock(window, cx);
        cx.notify();
    }

    /// Shows a Workspace. The view is this Client's own (ADR 0021): nothing goes to the
    /// Server, and a viewing-only connection can browse too.
    pub(super) fn select_workspace(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Choosing a Workspace shows it, whatever page covered it.
        let left_page = self.window_view(window).page != ContentPage::Workspace;
        self.show_page(ContentPage::Workspace, window, cx);
        let mut changed = self.show_view(key, workspace_id, None) || left_page;
        // A Workspace another window draws is still selected here, and shows its page:
        // the sidebar and the keys agree on the order (ADR 0043).
        if let Some(connection) = self.connection_mut(key)
            && connection.view_workspace != Some(workspace_id)
        {
            connection.view_workspace = Some(workspace_id);
            self.state_dirty = true;
            changed = true;
        }
        if changed | self.present_in_main(key, window) {
            self.rebuild_dock(window, cx);
        }
        cx.notify();
    }

    /// Shows a Workspace, and a Tab of it, in whichever window draws it, and brings that
    /// window forward among this Client's windows. Returns whether what is shown changed;
    /// the caller rebuilds the Dock when it did.
    pub(super) fn show_and_bring_forward(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        tab_id: Option<TabId>,
        cx: &mut App,
    ) -> bool {
        let changed = self.show_view(key, workspace_id, tab_id);
        let shown_tab = tab_id.or_else(|| {
            let connection = self.connection(key)?;
            connection.viewed_tab_id(connection.session()?, workspace_id)
        });
        let home = self.home_window(key, Some(workspace_id), shown_tab);
        // The window that shows it leaves its Ports page (ADR 0061), and stays in Tasks
        // mode, which shows the Workspace again only when left (ADR 0068).
        if let Some(view) = self.windows.iter_mut().find(|view| view.handle == home)
            && matches!(view.page, ContentPage::Ports(_) | ContentPage::Experts)
        {
            view.page = ContentPage::Workspace;
        }
        self.activate_window(home, cx);
        changed
    }

    /// A selection in the main window presents its Device there, even one another window
    /// draws: the main window then shows the page saying so (ADR 0043).
    fn present_in_main(&mut self, key: ConnectionKey, window: &Window) -> bool {
        if !self.is_main(window) || self.active_connection == key {
            return false;
        }
        self.active_connection = key;
        self.refresh_target_pane(key);
        true
    }

    /// A press inside a Pane. In Tasks it is the shown card's, and the press gives its
    /// terminal the keyboard (ADR 0068); anywhere else it selects the Pane.
    pub(crate) fn press_pane(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.in_tasks_mode(self.window_view(window)) {
            self.select_task_card(key, pane_id, true, window, cx);
            return true;
        }
        self.select_pane_as(key, pane_id, false, window, cx)
    }

    /// Shows a Pane's Tab and targets the Pane, whatever page covered it, Tasks included
    /// (ADR 0092). Pane focus inside a Tab is Session structure, so a connection that may
    /// mutate also tells the Server.
    pub(crate) fn select_pane(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Choosing its row reads even the Pane in front (ADR 0118).
        self.terminal_input.kept_unread = None;
        self.select_pane_as(key, pane_id, true, window, cx)
    }

    /// `select_pane`, where `jump` says whether going to another Pane of the shown Tab
    /// gets a place of its own for Go Back; a press inside the Pane only moves the focus
    /// (ADR 0093).
    pub(super) fn select_pane_as(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        jump: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The Tasks window shows Tasks alone: a Pane shows in the main window (ADR 0092).
        if self.window_view(window).scope == WindowScope::Tasks {
            self.in_window(self.main_window(), cx, move |this, window, cx| {
                this.select_pane_as(key, pane_id, jump, window, cx);
            });
            return true;
        }
        // A Member shows in its group chat.
        let (member, pane_id) = (pane_id, self.group_around(key, pane_id));
        let Some((workspace_id, tab_id, server_focused, can_mutate)) =
            self.connection(key).and_then(|connection| {
                let session = connection.session()?;
                let workspace = session.workspace_for_pane(pane_id)?;
                let tab = workspace
                    .tabs()
                    .iter()
                    .find(|tab| tab.panes().iter().any(|pane| pane.id() == pane_id))?;
                Some((
                    workspace.id(),
                    tab.id(),
                    tab.focused_pane().is_some_and(|pane| pane.id() == pane_id),
                    connection.can_mutate(),
                ))
            })
        else {
            return false;
        };
        // Showing a Pane shows its Workspace, whatever page covered it.
        self.show_page(ContentPage::Workspace, window, cx);
        self.show_view(key, workspace_id, Some(tab_id));
        // A Pane another window draws is shown there, and that window comes forward.
        let home = self.home_window(key, Some(workspace_id), Some(tab_id));
        self.leave_settings_for(home, window, cx);
        self.activate_window(home, cx);
        self.terminal_input.target = Some((key, pane_id));
        self.mark_pane_seen(key, pane_id);
        if can_mutate && !server_focused {
            self.send_layout_to(key, LayoutCommand::FocusPane { pane_id });
            if jump && let Some(view) = self.windows.iter_mut().find(|view| view.handle == home) {
                view.back_forward.jump();
            }
        }
        self.rebuild_dock(window, cx);
        self.focus_pane_panel(
            DockSurfaceKey {
                connection_key: key,
                tab_id,
            },
            pane_id,
            window,
            cx,
        );
        self.reclaim_terminal_sizing(key, pane_id, cx);
        if member != pane_id {
            self.show_member(key, member, window, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn set_target_pane(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        if !self
            .connection(key)
            .is_some_and(ServerConnection::can_mutate)
        {
            return None;
        }
        let changed = self.terminal_input.target != Some((key, pane_id));
        self.terminal_input.target = Some((key, pane_id));
        self.mark_pane_seen(key, pane_id);
        if changed {
            cx.notify();
        }
        Some(changed)
    }

    pub(super) fn send_layout(&mut self, command: LayoutCommand) {
        self.send_layout_to(self.input_connection(), command);
    }

    /// Shows a Tab; local, like `select_workspace`.
    pub(super) fn activate_tab_on(
        &mut self,
        key: ConnectionKey,
        tab_id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace_id) = self
            .connection(key)
            .and_then(ServerConnection::session)
            .and_then(|session| {
                session
                    .workspaces()
                    .iter()
                    .find(|workspace| workspace.tab(tab_id).is_some())
                    .map(Workspace::id)
            })
        else {
            return;
        };
        if self.show_view(key, workspace_id, Some(tab_id)) | self.present_in_main(key, window) {
            self.rebuild_dock(window, cx);
        }
        cx.notify();
    }

    /// Sends a command whose result this Client will show: the created Workspace or Tab,
    /// the shown diff or file. The view moves when its answer names it.
    pub(super) fn send_presenting_layout_to(
        &mut self,
        key: ConnectionKey,
        command: LayoutCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let request_id = self.send_layout_to(key, command)?;
        if self.present_in_main(key, window) {
            self.rebuild_dock(window, cx);
        }
        cx.notify();
        Some(request_id)
    }

    pub(super) fn send_layout_to(
        &mut self,
        key: ConnectionKey,
        command: LayoutCommand,
    ) -> Option<u64> {
        let connection = self.connection_mut(key)?;
        // While a dragged layout waits, only focus and more dragging go out.
        if connection.pending_layouts.any()
            && !matches!(
                &command,
                LayoutCommand::FocusPane { .. } | LayoutCommand::SetSplitRatios { .. }
            )
        {
            return None;
        }
        // A layout change also waits until the subscription and any resync are done.
        if !connection.can_mutate() {
            return None;
        }
        let targeted = matches!(
            &command,
            LayoutCommand::FocusPane { .. }
                | LayoutCommand::ClosePane { .. }
                | LayoutCommand::CloseTab { .. }
                | LayoutCommand::CloseWorkspace { .. }
        )
        .then(|| command.clone());
        let new_shell = super::switch::opens_shell(&command);
        let request_id = connection
            .outbox
            .call(condr_core::protocol::LayoutRequest::ApplyLayout(command))?;
        if let Some(command) = targeted {
            connection.targeted.insert(request_id, command);
        }
        if new_shell {
            connection.switches.asked(request_id);
        }
        #[cfg(feature = "test-support")]
        {
            connection.layout_commands_sent += 1;
        }
        Some(request_id)
    }

    pub(super) fn terminal_command(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        command: TerminalCommand,
    ) -> bool {
        let Some(connection) = self.connection_mut(key) else {
            return false;
        };
        let (Some(server_id), Some(session_id)) =
            (connection.model.server_id(), connection.model.session_id())
        else {
            return false;
        };
        // Focus is bookkeeping the Server must hear even for an exited Pane or mid-resync.
        if matches!(&command, TerminalCommand::Focus(_))
            || (connection.can_mutate() && !connection.model.exited().contains(&pane_id))
        {
            if command.is_typed() {
                connection.switches.used(pane_id);
            }
            connection.outbox.send(ClientMessage::Terminal {
                server_id,
                session_id,
                pane_id,
                command,
            })
        } else {
            false
        }
    }

    pub(super) fn reconnect_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.connect_server(self.input_connection(), window, cx);
    }

    pub(super) fn new_workspace_on(
        &mut self,
        key: ConnectionKey,
        root_directory: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send_new_workspace_layout(
            key,
            LayoutCommand::CreateWorkspace {
                root_directory,
                name: None,
            },
            window,
            cx,
        );
    }

    /// Creates a Workspace this Client asked for, shown once it is there; while First-run
    /// setup is open, listed there instead and shown when it closes (ADR 0105).
    pub(super) fn send_new_workspace_layout(
        &mut self,
        key: ConnectionKey,
        command: LayoutCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Its first Pane is where `git clone` runs (ADR 0059).
        let clones = matches!(
            &command,
            LayoutCommand::CreateWorkspaceDirectory {
                clone_url: Some(_),
                ..
            }
        );
        let request = if self.first_run.is_none() {
            self.send_presenting_layout_to(key, command, window, cx)
        } else {
            let request = self.send_layout_to(key, command);
            if let Some(request_id) = request
                && let Some(first_run) = self.first_run.as_mut()
            {
                first_run.creating.push((key, request_id));
            }
            cx.notify();
            request
        };
        if let Some(request_id) = request
            && !clones
        {
            self.new_workspace_asked(key, request_id);
        }
    }

    pub(super) fn choose_workspace_directory_on(
        &mut self,
        key: ConnectionKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(label) = self
            .connection(key)
            .map(|connection| connection.label.clone())
        else {
            return;
        };
        self.prompt_directory_on(
            key,
            t!("navigation.new_workspace_on", device = label).into_owned(),
            t!("navigation.create"),
            move |this, path, window, cx| this.new_workspace_on(key, path, window, cx),
            window,
            cx,
        );
    }

    pub(super) fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, _, workspace_id, _)) = self.presented() else {
            return;
        };
        self.new_tab_on(key, workspace_id, window, cx);
    }

    /// A Tab with a shell, which starts where the Pane this Client shows in that Workspace is.
    pub(super) fn new_terminal_tab(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cwd_from = self.connection(key).and_then(|connection| {
            let session = connection.session()?;
            let tab_id = connection.viewed_tab_id(session, workspace_id)?;
            Some(session.tab(tab_id)?.focused_pane()?.id())
        });
        self.send_presenting_layout_to(
            key,
            LayoutCommand::CreateTab {
                workspace_id,
                name: None,
                cwd_from,
            },
            window,
            cx,
        );
    }

    pub(super) fn activate_tab_at_index(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((key, session, workspace_id, _)) = self.presented() else {
            return;
        };
        let Some(tab) = session
            .workspace(workspace_id)
            .and_then(|workspace| workspace.tabs().get(index))
        else {
            return;
        };
        self.activate_tab_on(key, tab.id(), window, cx);
    }

    pub(super) fn cycle_tab(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, session, workspace_id, tab_id)) = self.presented() else {
            return;
        };
        let Some(workspace) = session.workspace(workspace_id) else {
            return;
        };
        let tabs = workspace.tabs();
        let Some(active_ix) = tabs.iter().position(|tab| tab.id() == tab_id) else {
            return;
        };
        let target_ix = (active_ix as isize + step).rem_euclid(tabs.len() as isize) as usize;
        self.activate_tab_on(key, tabs[target_ix].id(), window, cx);
    }

    /// Walks every Server's Workspaces in sidebar order, wrapping at both ends; a
    /// Server boundary is just another step. With nothing presented, Down starts at the
    /// first Workspace and Up at the last.
    pub(super) fn cycle_workspace(
        &mut self,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let all: Vec<(ConnectionKey, WorkspaceId)> = self
            .connections
            .iter()
            .filter_map(|connection| {
                connection
                    .presented_session()
                    .map(|session| (connection.key, session))
            })
            .flat_map(|(key, session)| {
                session
                    .workspaces()
                    .iter()
                    .map(move |workspace| (key, workspace.id()))
            })
            .collect();
        if all.is_empty() {
            return;
        }
        let current = self
            .presented()
            .map(|(key, _, workspace_id, _)| (key, workspace_id));
        let target_ix = match current.and_then(|current| all.iter().position(|w| *w == current)) {
            Some(ix) => (ix as isize + step).rem_euclid(all.len() as isize) as usize,
            None if step > 0 => 0,
            None => all.len() - 1,
        };
        let (key, workspace_id) = all[target_ix];
        self.select_workspace(key, workspace_id, window, cx);
    }

    pub(super) fn toggle_sidebar(&mut self, window: &Window, cx: &mut Context<Self>) {
        let view = self.window_view_mut(window);
        // The Tasks window has no sidebar (ADR 0069).
        if view.scope == WindowScope::Tasks {
            return;
        }
        view.sidebars.collapsed = !view.sidebars.collapsed;
        self.schedule_state_save(cx);
        cx.notify();
    }

    pub(super) fn split(&mut self, direction: SplitDirection) {
        if let Some(pane_id) = self.focused_pane() {
            self.send_layout(LayoutCommand::SplitPane {
                pane_id,
                direction,
                focus: true,
            });
        }
    }

    pub(super) fn focus_direction(&mut self, direction: PaneDirection) {
        if let Some(pane_id) = self.focused_pane() {
            self.send_layout(LayoutCommand::FocusPaneDirection { pane_id, direction });
        }
    }

    pub(super) fn resize_direction(&mut self, direction: PaneDirection) {
        if let Some(pane_id) = self.focused_pane() {
            self.send_layout(LayoutCommand::ResizePane {
                pane_id,
                direction,
                amount: 0.05,
            });
        }
    }

    pub(super) fn swap_direction(&mut self, direction: PaneDirection) {
        if let Some(pane_id) = self.focused_pane() {
            self.send_layout(LayoutCommand::SwapPane { pane_id, direction });
        }
    }

    pub(super) fn toggle_zoom(&mut self) {
        if let Some(pane_id) = self.focused_pane() {
            self.send_layout(LayoutCommand::TogglePaneZoom { pane_id });
        }
    }

    pub(super) fn close_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane_id) = self.focused_pane() {
            self.close_pane_on(self.input_connection(), pane_id, window, cx);
        }
    }

    pub(super) fn close_pane_on(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_close_on(
            key,
            LayoutCommand::ClosePane { pane_id },
            self.only_pane_of_workspace(key, pane_id),
            window,
            cx,
        );
    }

    /// `close_pane_on` from an Agent's menu, which asks about the Agent and names no Pane
    /// (ADR 0118). An Agent's Pane has no unsaved text to ask about first.
    pub(super) fn close_agent_on(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = LayoutCommand::ClosePane { pane_id };
        let team = self.connection(key);
        let team = team.is_some_and(|connection| connection.model.team(pane_id).is_some());
        let prompt = if self.only_pane_of_workspace(key, pane_id) {
            Some(self.close_workspace_prompt(key, &command, cx))
        } else {
            let prompt = self.workers_closed_by(key, &command, cx);
            prompt.map(|(title, description)| match team {
                true => (title, description),
                false => (t!("navigation.close_agent.title"), description),
            })
        };
        self.close_after(key, command, prompt, window, cx);
    }

    fn only_pane_of_workspace(&self, key: ConnectionKey, pane_id: PaneId) -> bool {
        let session = self.connection(key).and_then(ServerConnection::session);
        session.is_some_and(|session| {
            session.workspaces().iter().any(|workspace| {
                workspace.tabs().len() == 1
                    && workspace.tabs()[0].panes().len() == 1
                    && workspace.tabs()[0].panes()[0].id() == pane_id
            })
        })
    }

    pub(super) fn close_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, session, workspace_id, tab_id)) = self.presented() else {
            return;
        };
        let Some(workspace) = session.workspace(workspace_id) else {
            return;
        };
        self.close_tab_id(key, tab_id, workspace.tabs().len() == 1, window, cx);
    }

    pub(super) fn close_tab_id(
        &mut self,
        key: ConnectionKey,
        tab_id: TabId,
        closes_workspace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_close_on(
            key,
            LayoutCommand::CloseTab { tab_id },
            closes_workspace,
            window,
            cx,
        );
    }

    pub(super) fn close_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, _, workspace_id, _)) = self.presented() else {
            return;
        };
        self.close_workspace_id(key, workspace_id, window, cx);
    }

    pub(super) fn close_workspace_id(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_close_on(
            key,
            LayoutCommand::CloseWorkspace { workspace_id },
            true,
            window,
            cx,
        );
    }

    pub(super) fn confirm_close_on(
        &mut self,
        key: ConnectionKey,
        command: LayoutCommand,
        closes_workspace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A Preview Pane's unsaved text is asked about first (ADR 0045, ADR 0078).
        let scope = match command {
            LayoutCommand::ClosePane { pane_id } => Some(UnsavedScope::Pane(key, pane_id)),
            LayoutCommand::CloseTab { tab_id } => Some(UnsavedScope::Tab(key, tab_id)),
            LayoutCommand::CloseWorkspace { workspace_id } => {
                Some(UnsavedScope::Workspace(key, workspace_id))
            }
            _ => None,
        };
        match scope {
            Some(scope) => self.confirm_unsaved(
                scope,
                Box::new(move |this, window, cx| {
                    this.confirm_close_now(key, command, closes_workspace, window, cx)
                }),
                window,
                cx,
            ),
            None => self.confirm_close_now(key, command, closes_workspace, window, cx),
        }
    }

    fn confirm_close_now(
        &mut self,
        key: ConnectionKey,
        command: LayoutCommand,
        closes_workspace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prompt = if closes_workspace {
            Some(self.close_workspace_prompt(key, &command, cx))
        } else {
            self.workers_closed_by(key, &command, cx)
        };
        self.close_after(key, command, prompt, window, cx);
    }

    /// Closes at once, or once `prompt`, a title and a description, is confirmed.
    fn close_after(
        &mut self,
        key: ConnectionKey,
        command: LayoutCommand,
        prompt: Option<(Cow<'static, str>, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((title, description)) = prompt else {
            self.send_layout_to(key, command);
            return;
        };
        confirm_danger(
            cx.weak_entity(),
            DangerConfirm::new(title, description, t!("navigation.close")),
            move |this, _, _| {
                this.send_layout_to(key, command.clone());
            },
            window,
            cx,
        );
    }

    /// The Panes `command` closes.
    fn panes_closed_by(&self, key: ConnectionKey, command: &LayoutCommand) -> Vec<PaneId> {
        let session = self.connection(key).and_then(ServerConnection::session);
        let Some(session) = session else {
            return Vec::new();
        };
        let tabs = match *command {
            LayoutCommand::ClosePane { pane_id } => return vec![pane_id],
            LayoutCommand::CloseTab { tab_id } => session.tab(tab_id).into_iter().collect(),
            LayoutCommand::CloseWorkspace { workspace_id } => session
                .workspace(workspace_id)
                .map_or_else(Vec::new, |workspace| workspace.tabs().iter().collect()),
            _ => Vec::new(),
        };
        let panes = tabs.into_iter().flat_map(|tab| tab.panes());
        panes.map(|pane| pane.id()).collect()
    }

    /// The group chats `command` closes that are not to go unasked.
    fn groups_closed_by(
        &self,
        key: ConnectionKey,
        command: &LayoutCommand,
        cx: &App,
    ) -> Vec<ClosedGroup> {
        let panes = self.panes_closed_by(key, command).into_iter();
        panes
            .filter_map(|pane| self.group_closed(key, pane, cx))
            .collect()
    }

    /// The confirmation closing a whole Workspace needs, in which whatever runs ends.
    fn close_workspace_prompt(
        &self,
        key: ConnectionKey,
        command: &LayoutCommand,
        cx: &App,
    ) -> (Cow<'static, str>, String) {
        let description = t!("navigation.close_workspace.description").into_owned();
        let groups = self.groups_closed_by(key, command, cx);
        let lines = std::iter::once(description).chain(lost_with(&groups));
        (
            t!("navigation.close_workspace.title"),
            lines.collect::<Vec<_>>().join("\n"),
        )
    }

    /// The confirmation a Pane or Tab close needs because it would stop a running Agent or
    /// take a group chat with it.
    fn workers_closed_by(
        &self,
        key: ConnectionKey,
        command: &LayoutCommand,
        cx: &App,
    ) -> Option<(Cow<'static, str>, String)> {
        let connection = self.connection(key)?;
        let pane = matches!(command, LayoutCommand::ClosePane { .. });
        let panes = self.panes_closed_by(key, command);
        let agents: Vec<_> = panes
            .iter()
            .filter(|pane_id| !connection.model.chat_is_empty(**pane_id))
            .filter(|pane_id| connection.model.team(**pane_id).is_none())
            .filter_map(|pane_id| connection.model.agents().get(pane_id))
            .collect();
        let groups = self.groups_closed_by(key, command, cx);
        let lost = lost_with(&groups);
        if let ([], [group]) = (agents.as_slice(), groups.as_slice()) {
            return Some((t!("group.close.title", name = group.team), lost?));
        }
        let stopped = match (agents.as_slice(), pane) {
            ([], _) => None,
            ([agent], true) => Some(t!(
                "navigation.close_pane.agent",
                agent = agent.kind.label()
            )),
            ([agent], false) => Some(t!("navigation.close_tab.agent", agent = agent.kind.label())),
            (agents, true) => Some(t!("navigation.close_pane.agents", count = agents.len())),
            (agents, false) => Some(t!("navigation.close_tab.agents", count = agents.len())),
        };
        let lines = stopped.map(Cow::into_owned).into_iter().chain(lost);
        let lines: Vec<String> = lines.collect();
        if lines.is_empty() {
            return None;
        }
        let title = if pane {
            t!("navigation.close_pane.title")
        } else {
            t!("navigation.close_tab.title")
        };
        Some((title, lines.join("\n")))
    }
}
