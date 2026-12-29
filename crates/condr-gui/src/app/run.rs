//! Run configurations (ADR 0088): the commands a repository's `condr.toml` names under
//! `[run]`, picked and run from the Run widget in the title bar, each in a Tab of its own
//! named after it, and edited by one editor that the Run Configurations dialog and
//! Settings > Workspaces both show.

mod configurations;
mod widget;

pub(in crate::app) use configurations::{RunConfigurationsDialog, RunEditor, RunEditorEvent};

use super::*;
use condr_core::protocol::{RepositorySettings, RunEntry};
use gpui_kit::component::checkbox::Checkbox;
use rust_i18n::t;

/// How long ▶ spins at most: a shell without integration never says its command started.
const RUN_START_LIMIT: Duration = Duration::from_secs(10);

/// What a Device's Run widgets wait on: ▶ sent and its command not seen yet, and ■ sent
/// once to a Tab whose command still runs.
#[derive(Default)]
pub(super) struct DeviceRuns {
    /// Configurations ▶ sent, by Workspace and name, with the request that sent each:
    /// the widget's ▶ spins meanwhile.
    starting: HashMap<(WorkspaceId, String), u64>,
    /// Run Tabs' Panes ■ sent Ctrl+C to, whose next ■ closes them while they still run.
    stopping: HashSet<PaneId>,
}

impl DeviceRuns {
    /// ▶ sent `name` in `workspace_id` with `request_id`.
    fn started(&mut self, workspace_id: WorkspaceId, name: String, request_id: u64) {
        self.starting.insert((workspace_id, name), request_id);
    }

    pub(super) fn is_starting(&self, workspace_id: WorkspaceId, name: &str) -> bool {
        self.starting.contains_key(&(workspace_id, name.to_owned()))
    }

    /// The command ▶ sent was seen, or `request_id`'s wait ran out; says whether ▶
    /// stopped spinning. With a request id, only that ▶'s wait ends.
    fn stop_starting(
        &mut self,
        workspace_id: WorkspaceId,
        name: String,
        request_id: Option<u64>,
    ) -> bool {
        let key = (workspace_id, name);
        if request_id.is_some_and(|request_id| self.starting.get(&key) != Some(&request_id)) {
            return false;
        }
        self.starting.remove(&key).is_some()
    }

    /// The Server refused `request_id`: ▶ stops spinning for what it sent.
    pub(super) fn refused(&mut self, request_id: u64) {
        self.starting.retain(|_, sent| *sent != request_id);
    }

    /// ■ for the Tab whose command runs in `pane_id`: true the first time, which sends
    /// Ctrl+C; after that its Tab closes.
    pub(super) fn stop(&mut self, pane_id: PaneId) -> bool {
        self.stopping.insert(pane_id)
    }

    pub(super) fn command_ended(&mut self, pane_id: PaneId) {
        self.stopping.remove(&pane_id);
    }

    /// A Bootstrap: a ■ sent before it is not known to have landed, and the next one
    /// asks again.
    pub(super) fn bootstrapped(&mut self) {
        self.stopping.clear();
    }
}

/// The Run widget's dropdown and the Run Configurations dialog (ADR 0088).
#[derive(Default)]
pub(super) struct RunState {
    /// The Workspace whose Run widget shows its dropdown.
    pub(super) menu: Option<(ConnectionKey, WorkspaceId)>,
    /// The open Run Configurations dialog.
    pub(super) configurations: Option<RunConfigurationsDialog>,
}

/// A run configuration's Tab: the Pane its command runs in, and whether it still runs,
/// as the shell said (OSC 133).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct RunTab {
    pub(super) tab_id: TabId,
    pub(super) pane_id: PaneId,
    pub(super) running: bool,
}

impl Condr {
    /// What the repository `workspace_id` follows declares, once the Server answered.
    pub(super) fn run_settings(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
    ) -> Option<&RepositorySettings> {
        self.connection(key)?
            .repositories
            .settings(workspace_id)?
            .as_ref()
            .ok()
    }

    /// The Workspace's Tabs that run a configuration, by its name, in Tab order.
    pub(super) fn run_tabs(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
    ) -> Vec<(String, RunTab)> {
        let Some(connection) = self.connection(key) else {
            return Vec::new();
        };
        let Some(workspace) = connection
            .session()
            .and_then(|session| session.workspace(workspace_id))
        else {
            return Vec::new();
        };
        workspace
            .tabs()
            .iter()
            .filter_map(|tab| {
                let pane_id = tab.focused_pane()?.id();
                Some((
                    tab.run()?.to_owned(),
                    RunTab {
                        tab_id: tab.id(),
                        pane_id,
                        running: connection.model.running_commands().contains(&pane_id),
                    },
                ))
            })
            .collect()
    }

    /// The configuration the widget shows: the one last picked for this repository on
    /// this Device, else the first.
    pub(super) fn selected_run<'a>(
        &self,
        key: ConnectionKey,
        settings: &'a RepositorySettings,
    ) -> Option<&'a RunEntry> {
        let picked = self
            .connection(key)
            .and_then(|connection| connection.model.server_id())
            .and_then(|server| self.remembered.servers.get(&server))
            .and_then(|server| server.run_selections.get(&settings.repository));
        picked
            .and_then(|name| settings.run.iter().find(|entry| entry.name == *name))
            .or_else(|| settings.run.first())
    }

    pub(super) fn select_run(
        &mut self,
        key: ConnectionKey,
        repository: PathBuf,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self
            .connection(key)
            .and_then(|connection| connection.model.server_id())
        else {
            return;
        };
        self.remember(cx, |state| {
            state
                .servers
                .entry(server)
                .or_default()
                .run_selections
                .insert(repository, name);
        });
        cx.notify();
    }

    /// Asks for the run configurations of the Workspace `window` shows, the first time
    /// it shows it.
    pub(super) fn ask_run_settings(&mut self, window: &Window) {
        let Some((key, _, workspace_id, _)) = self.presented_in(self.window_view(window)) else {
            return;
        };
        if self.connection(key).is_some_and(|connection| {
            connection.can_mutate() && connection.repositories.wants(workspace_id)
        }) {
            self.request_repository_settings(key, workspace_id);
        }
    }

    /// A Workspace's files changed: what any Workspace of that repository knows of its
    /// `condr.toml` is asked again, the old answer showing meanwhile.
    pub(super) fn refresh_run_settings(&mut self, key: ConnectionKey, workspace_id: WorkspaceId) {
        let Some(connection) = self.connection(key) else {
            return;
        };
        let root = connection
            .session()
            .and_then(|session| session.workspace(workspace_id))
            .map(|workspace| workspace.root_directory().to_path_buf());
        let repositories = &connection.repositories;
        let stale: Vec<WorkspaceId> = repositories
            .answers()
            .filter(|(cached, answer)| {
                !repositories.is_pending(*cached)
                    && (*cached == workspace_id
                        || answer
                            .as_ref()
                            .is_ok_and(|settings| Some(&settings.repository) == root.as_ref()))
            })
            .map(|(cached, _)| cached)
            .collect();
        for cached in stale {
            self.request_repository_settings(key, cached);
        }
    }

    /// Runs `entry` in `workspace_id`: asks first when its command is not approved, and,
    /// as IDEA's ▶ and ⟳ both do, when it already runs and may not run twice.
    pub(super) fn run_configuration(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        entry: RunEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let running = !entry.parallel
            && self
                .run_tabs(key, workspace_id)
                .iter()
                .any(|(name, tab)| *name == entry.name && tab.running);
        if !entry.approved {
            self.confirm_run_approval(key, workspace_id, entry, running, window, cx);
        } else if running && !self.remembered.rerun_without_asking {
            self.confirm_rerun(key, workspace_id, entry, window, cx);
        } else {
            self.send_run(key, workspace_id, &entry, false, running, window, cx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn send_run(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        entry: &RunEntry,
        approve: bool,
        restart: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(request_id) = self.send_presenting_layout_to(
            key,
            LayoutCommand::RunCommand {
                workspace_id,
                name: entry.name.clone(),
                command: entry.runs.clone(),
                approve,
                restart,
            },
            window,
            cx,
        ) else {
            return;
        };
        // One that runs already shows ⟳ and ■.
        if restart {
            return;
        }
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let name = entry.name.clone();
        connection
            .runs
            .started(workspace_id, name.clone(), request_id);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RUN_START_LIMIT).await;
            let _ = this.update(cx, |this, cx| {
                if this.connection_mut(key).is_some_and(|connection| {
                    connection
                        .runs
                        .stop_starting(workspace_id, name, Some(request_id))
                }) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Whether ▶ was sent for `name` and its command has not been seen yet.
    pub(super) fn run_is_starting(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        name: &str,
    ) -> bool {
        self.connection(key)
            .is_some_and(|connection| connection.runs.is_starting(workspace_id, name))
    }

    /// The shell said whether `pane_id`'s command runs: the connection holds it, a start is
    /// seen, and an ended one is no longer being stopped.
    pub(super) fn command_running_changed(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        running: bool,
        cx: &mut Context<Self>,
    ) {
        if running {
            if let Some(connection) = self.connection_mut(key) {
                connection.switches.used(pane_id);
            }
            self.run_seen(key, pane_id, cx);
        } else if let Some(connection) = self.connection_mut(key) {
            connection.runs.command_ended(pane_id);
        }
    }

    /// A command started or ended in `pane_id`: the configuration whose Tab it is has
    /// stopped starting.
    pub(super) fn run_seen(&mut self, key: ConnectionKey, pane_id: PaneId, cx: &mut Context<Self>) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let Some((workspace_id, name)) = connection.session().and_then(|session| {
            session.workspaces().iter().find_map(|workspace| {
                workspace.tabs().iter().find_map(|tab| {
                    let name = tab
                        .run()
                        .filter(|_| tab.focused_pane().is_some_and(|pane| pane.id() == pane_id))?;
                    Some((workspace.id(), name.to_owned()))
                })
            })
        }) else {
            return;
        };
        if connection.runs.stop_starting(workspace_id, name, None) {
            cx.notify();
        }
    }

    /// The command as it runs, the first time or since it changed: running it approves it.
    fn confirm_run_approval(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        entry: RunEntry,
        restart: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.weak_entity();
        let entry = Rc::new(entry);
        window.defer(cx, move |window, cx| {
            let buttons = AlertButtons {
                ok: t!("dialogs.worktree.run").into(),
                ok_variant: ButtonVariant::Primary,
                cancel: t!("dialogs.cancel").into(),
            };
            window.open_alert(cx, buttons, move |alert, _, cx| {
                let (owner, entry) = (owner.clone(), entry.clone());
                let command = div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(cx.theme().mono_font_size)
                    .child(entry.runs.clone());
                alert
                    .title(t!("run.approve_title", name = entry.name.clone()))
                    .description(
                        v_flex()
                            .gap_2()
                            .child(command)
                            .child(t!("dialogs.worktree.run_remembered")),
                    )
                    .on_ok(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.send_run(key, workspace_id, &entry, true, restart, window, cx);
                        });
                        true
                    })
            });
        });
    }

    /// IDEA's "Process Is Running": the configuration may not run twice, so running it
    /// again stops the one that runs, unless the person said not to ask.
    fn confirm_rerun(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        entry: RunEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.weak_entity();
        let entry = Rc::new(entry);
        let quiet = Rc::new(Cell::new(false));
        window.defer(cx, move |window, cx| {
            let buttons = AlertButtons {
                ok: t!("run.running.stop_and_rerun").into(),
                ok_variant: ButtonVariant::Primary,
                cancel: t!("dialogs.cancel").into(),
            };
            window.open_alert(cx, buttons, move |alert, _, _| {
                let (owner, entry, ok_quiet) = (owner.clone(), entry.clone(), quiet.clone());
                let toggle = quiet.clone();
                alert
                    .title(t!("run.running.title", name = entry.name.clone()))
                    .description(
                        v_flex()
                            .gap_3()
                            .child(t!("run.running.description", name = entry.name.clone()))
                            .child(
                                Checkbox::new("run-rerun-quiet")
                                    .label(SharedString::from(
                                        t!("run.running.do_not_ask").into_owned(),
                                    ))
                                    .checked(quiet.get())
                                    .on_click(move |checked, window, _| {
                                        toggle.set(*checked);
                                        window.refresh();
                                    }),
                            ),
                    )
                    .on_ok(move |_, window, cx| {
                        let quiet = ok_quiet.get();
                        let _ = owner.update(cx, |this, cx| {
                            if quiet {
                                this.remember(cx, |state| state.rerun_without_asking = true);
                            }
                            this.send_run(key, workspace_id, &entry, false, true, window, cx);
                        });
                        true
                    })
            });
        });
    }

    /// ■: Ctrl+C to each Tab's command, as the person would press it; pressed again while
    /// one still runs, its Tab closes and takes the command with it.
    pub(super) fn stop_runs(
        &mut self,
        key: ConnectionKey,
        tabs: impl IntoIterator<Item = RunTab>,
        cx: &mut Context<Self>,
    ) {
        for tab in tabs.into_iter().filter(|tab| tab.running) {
            if self
                .connection_mut(key)
                .is_some_and(|connection| connection.runs.stop(tab.pane_id))
            {
                self.terminal_command(
                    key,
                    tab.pane_id,
                    TerminalCommand::Key {
                        key: TerminalKey::Character("c".into()),
                        modifiers: TerminalModifiers {
                            control: true,
                            ..TerminalModifiers::default()
                        },
                        kind: TerminalKeyEventKind::Press,
                    },
                );
            } else {
                self.send_layout_to(key, LayoutCommand::CloseTab { tab_id: tab.tab_id });
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the app module's glob brings in GPUI's `#[test]` macro.
    use super::DeviceRuns;
    use condr_core::{PaneId, WorkspaceId};

    #[test]
    fn play_spins_until_its_command_is_seen_refused_or_its_own_wait_ends() {
        let workspace = WorkspaceId::from_u64(1);
        let mut runs = DeviceRuns::default();
        runs.started(workspace, "dev".into(), 5);
        assert!(runs.is_starting(workspace, "dev"));
        assert!(
            runs.stop_starting(workspace, "dev".into(), None),
            "seen running"
        );
        assert!(!runs.is_starting(workspace, "dev"));

        runs.started(workspace, "dev".into(), 5);
        runs.started(workspace, "dev".into(), 6);
        assert!(
            !runs.stop_starting(workspace, "dev".into(), Some(5)),
            "an older ▶'s wait leaves the newer one spinning"
        );
        assert!(runs.stop_starting(workspace, "dev".into(), Some(6)));

        runs.started(workspace, "test".into(), 7);
        runs.refused(7);
        assert!(!runs.is_starting(workspace, "test"));
    }

    #[test]
    fn stop_sends_ctrl_c_once_until_the_command_ends_or_a_bootstrap_comes() {
        let pane = PaneId::from_u64(3);
        let mut runs = DeviceRuns::default();
        assert!(runs.stop(pane), "the first ■ sends Ctrl+C");
        assert!(!runs.stop(pane), "the second closes the Tab");
        runs.command_ended(pane);
        assert!(runs.stop(pane));
        runs.bootstrapped();
        assert!(runs.stop(pane));
    }
}
