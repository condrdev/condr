use super::*;
use crate::widgets::dialogs::{DangerConfirm, confirm_danger};
use rust_i18n::t;

impl Condr {
    pub(super) fn action_activate_tab(
        &mut self,
        action: &ActivateTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) || self.in_tasks_mode(self.window_view(window)) {
            return;
        }
        self.activate_tab_at_index(action.index, window, cx);
    }

    /// Handled here, the global handler only quits.
    // ponytail: Cmd+Q from the Settings window reaches only the global handler.
    pub(super) fn action_quit_app(
        &mut self,
        _: &QuitApp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_quit(Box::new(|_, _, cx| cx.quit()), window, cx);
    }

    /// Quitting cancels transfers, stops the Agents at work when nothing keeps running
    /// after it, and takes every Preview Pane's unsaved text with it, so it asks first,
    /// about each once (ADR 0045, ADR 0061, ADR 0111); `quit` runs once agreed.
    pub(super) fn confirm_quit(
        &mut self,
        quit: Continuation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let live = self.live_transfers();
        if live == 0 {
            return self.confirm_interrupted_agents(quit, window, cx);
        }
        let confirm = DangerConfirm {
            title: if live == 1 {
                t!("actions.quit_transfers.title.one", count = live)
            } else {
                t!("actions.quit_transfers.title.other", count = live)
            }
            .into_owned(),
            description: t!("actions.quit_transfers.description").into_owned(),
            ok: t!("actions.quit_transfers.quit").into(),
            cancel: t!("actions.quit_transfers.keep_going").into(),
        };
        let quit = std::cell::Cell::new(Some(quit));
        confirm_danger(
            cx.weak_entity(),
            confirm,
            move |this, window, cx| {
                if let Some(quit) = quit.take() {
                    this.confirm_interrupted_agents(quit, window, cx);
                }
            },
            window,
            cx,
        );
    }

    /// Unsaved text is asked about last: saving or dropping it is done by the time the
    /// next question could still be cancelled.
    fn confirm_interrupted_agents(
        &mut self,
        quit: Continuation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let agents = self.agents_quitting_interrupts();
        if agents == 0 {
            return self.confirm_unsaved(UnsavedScope::All, quit, window, cx);
        }
        let confirm = DangerConfirm::new(
            t!("actions.quit_agents.title"),
            if agents == 1 {
                t!("actions.quit_agents.description.one", count = agents)
            } else {
                t!("actions.quit_agents.description.other", count = agents)
            },
            t!("actions.quit_agents.quit"),
        );
        let quit = std::cell::Cell::new(Some(quit));
        confirm_danger(
            cx.weak_entity(),
            confirm,
            move |this, window, cx| {
                if let Some(quit) = quit.take() {
                    this.confirm_unsaved(UnsavedScope::All, quit, window, cx);
                }
            },
            window,
            cx,
        );
    }
}

macro_rules! action_handlers {
    ($($name:ident($action:ty) |$this:ident, $window:ident, $cx:ident| $body:block)*) => {
        impl Condr {
            $(
                pub(super) fn $name(
                    &mut self,
                    _: &$action,
                    window: &mut Window,
                    cx: &mut Context<Self>,
                ) {
                    // A modal dialog owns the keyboard: Ctrl+Shift+W while renaming must
                    // not close a Pane behind it (herdr routes modal input first).
                    if window.has_active_dialog(cx) {
                        return;
                    }
                    // Tasks mode shows no Tab for these to act on (ADR 0068).
                    if self.in_tasks_mode(self.window_view(window))
                        && super::tasks::inert_in_tasks_mode(std::any::TypeId::of::<$action>())
                    {
                        return;
                    }
                    #[allow(unused_variables)]
                    let ($this, $window, $cx) = (self, window, cx);
                    $body
                }
            )*
        }
    };
}

action_handlers! {
    action_add_server(AddServer) |this, window, cx| { this.open_add_device(None, window, cx); }
    action_reconnect(ReconnectServer) |this, window, cx| {
        this.reconnect_active(window, cx);
        cx.notify();
    }
    action_new_workspace(NewWorkspace) |this, window, cx| {
        this.open_new_workspace(this.input_connection(), None, window, cx);
    }
    action_new_tab(NewTab) |this, window, cx| { this.new_tab(window, cx); }
    action_new_chat(NewChat) |this, _window, _cx| { this.new_chat(); }
    action_open_past_conversations(OpenPastConversations) |this, window, cx| {
        let workspace = this.presented().map(|(_, _, workspace_id, _)| workspace_id);
        this.open_past_conversations(this.input_connection(), workspace, window, cx);
    }
    action_open_settings(OpenSettings) |this, window, cx| { this.open_settings(window, cx); }
    action_open_first_run_setup(OpenFirstRunSetup) |this, _window, cx| { this.open_first_run(cx); }
    action_rename_workspace(RenameWorkspace) |this, window, cx| {
        this.prompt_rename_workspace(window, cx);
    }
    action_run(Run) |this, window, cx| { this.prompt_run(window, cx); }
    action_edit_run_configurations(EditRunConfigurations) |this, window, cx| {
        this.prompt_run_configurations(window, cx);
    }
    action_rename_tab(RenameTab) |this, window, cx| { this.prompt_rename_tab(window, cx); }
    action_close_pane(ClosePane) |this, window, cx| { this.close_pane(window, cx); }
    action_close_tab(CloseTab) |this, window, cx| { this.close_tab(window, cx); }
    action_close_workspace(CloseWorkspace) |this, window, cx| {
        this.close_workspace(window, cx);
    }
    action_next_tab(NextTab) |this, window, cx| { this.cycle_tab(1, window, cx); }
    action_previous_tab(PreviousTab) |this, window, cx| { this.cycle_tab(-1, window, cx); }
    action_split_right(SplitRight) |this, window, cx| {
        this.split(SplitDirection::Horizontal);
    }
    action_split_down(SplitDown) |this, window, cx| { this.split(SplitDirection::Vertical); }
    action_focus_left(FocusLeft) |this, window, cx| { this.focus_direction(PaneDirection::Left); }
    action_focus_right(FocusRight) |this, window, cx| {
        this.focus_direction(PaneDirection::Right);
    }
    action_focus_up(FocusUp) |this, window, cx| { this.focus_direction(PaneDirection::Up); }
    action_focus_down(FocusDown) |this, window, cx| { this.focus_direction(PaneDirection::Down); }
    action_resize_left(ResizeLeft) |this, window, cx| {
        this.resize_direction(PaneDirection::Left);
    }
    action_resize_right(ResizeRight) |this, window, cx| {
        this.resize_direction(PaneDirection::Right);
    }
    action_resize_up(ResizeUp) |this, window, cx| { this.resize_direction(PaneDirection::Up); }
    action_resize_down(ResizeDown) |this, window, cx| {
        this.resize_direction(PaneDirection::Down);
    }
    action_swap_left(SwapLeft) |this, window, cx| { this.swap_direction(PaneDirection::Left); }
    action_swap_right(SwapRight) |this, window, cx| { this.swap_direction(PaneDirection::Right); }
    action_swap_up(SwapUp) |this, window, cx| { this.swap_direction(PaneDirection::Up); }
    action_swap_down(SwapDown) |this, window, cx| { this.swap_direction(PaneDirection::Down); }
    action_toggle_zoom(ToggleZoom) |this, window, cx| { this.toggle_zoom(); }
    action_find(Find) |this, window, cx| { this.open_find(window, cx); }
    action_focus_chat(FocusChat) |this, window, cx| { this.focus_chat(window, cx); }
    action_toggle_sidebar(ToggleSidebar) |this, window, cx| { this.toggle_sidebar(window, cx); }
    action_toggle_right_sidebar(ToggleRightSidebar) |this, window, cx| { this.toggle_right_sidebar(cx); }
    action_open_git_graph(OpenGitGraph) |this, window, cx| { this.open_git_graph_action(window, cx); }
    action_toggle_tasks(ToggleTasks) |this, window, cx| { this.toggle_tasks(window, cx); }
    action_toggle_experts(ToggleExperts) |this, window, cx| { this.toggle_experts(window, cx); }
    action_toggle_ports(TogglePorts) |this, window, cx| { this.toggle_ports(window, cx); }
    action_new_task(NewTask) |this, window, cx| { this.new_task(window, cx); }
    action_next_workspace(NextWorkspace) |this, window, cx| {
        this.cycle_workspace(1, window, cx);
    }
    action_previous_workspace(PreviousWorkspace) |this, window, cx| {
        this.cycle_workspace(-1, window, cx);
    }
    action_next_agent(NextAgent) |this, window, cx| { this.cycle_agent(1, window, cx); }
    action_previous_agent(PreviousAgent) |this, window, cx| { this.cycle_agent(-1, window, cx); }
    action_go_back(GoBack) |this, window, cx| { this.go_back_forward(-1, window, cx); }
    action_go_forward(GoForward) |this, window, cx| { this.go_back_forward(1, window, cx); }
}
