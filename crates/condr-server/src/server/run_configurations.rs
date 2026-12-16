//! A run configuration's command in a Tab of its own (ADR 0084, ADR 0088): typed once the
//! shell is at its prompt, typed again in the Tab where it ran, or, when the command Rerun
//! stopped with Ctrl+C still runs, run in a new Tab.

use super::pane_input::{End, InputKind, PROMPT_TIMEOUT, PendingInput, Step, Then};
use super::scripts::plain_command;
use super::*;

/// A new Tab for the run configuration `name`, named after it, `dev (2)` beside another
/// one, where its command runs once the shell is at its prompt (ADR 0088).
pub(super) fn open_run_tab(
    state: &mut RuntimeState,
    workspace_id: WorkspaceId,
    name: String,
    script: PathBuf,
) -> Result<LayoutEffect, String> {
    let taken: Vec<String> = state
        .session
        .workspace(workspace_id)
        .ok_or_else(|| "unknown Workspace".to_string())?
        .tabs()
        .iter()
        .map(|tab| tab.name().to_owned())
        .collect();
    let title = std::iter::once(name.clone())
        .chain((2..).map(|instance| format!("{name} ({instance})")))
        .find(|title| !taken.contains(title))
        .expect("an unbounded sequence has a free name");
    let mut effect = apply_layout_command(
        state,
        LayoutCommand::CreateTab {
            workspace_id,
            name: Some(title),
            cwd_from: None,
        },
    )?;
    if let LayoutResult::TabCreated { tab_id, pane_id } = effect.result {
        // The Tab's configuration is part of its structure: Clients and the Snapshot hear
        // of the Tab with it.
        state.session.set_tab_run(tab_id, Some(name));
        state.schedule_snapshot(state.session.snapshot());
        effect.event = state.layout_changed_event();
        state.queue_run(pane_id, script);
    }
    Ok(effect)
}

/// How long a command Rerun stopped with Ctrl+C has to end before its Tab is closed and the
/// command runs in a new one (ADR 0088).
const RESTART_TIMEOUT: Duration = Duration::from_secs(5);

/// A run configuration's command, until its Tab's shell is at the prompt (ADR 0084,
/// ADR 0088). A restart whose command outlasts its Ctrl+C closes the Tab and runs the
/// command in a new one.
struct PendingRun {
    script: PathBuf,
    deadline: Instant,
    /// Into the Tab where it ran before: keys typed there since do not stop it, but a
    /// shell that marks no command's end does, since Condr could not tell it ended.
    again: bool,
    restart: Option<RunRestart>,
    /// Typed into a shell that tells commands' ends: how many it had told.
    ended_before: Option<u64>,
}

/// The run configuration's Tab, closed for a new one when the command Rerun stopped with
/// Ctrl+C still runs at the deadline.
pub(super) struct RunRestart {
    pub(super) workspace_id: WorkspaceId,
    pub(super) tab_id: condr_core::TabId,
    pub(super) name: String,
}

impl RuntimeState {
    pub(super) fn queue_run(&mut self, pane_id: PaneId, script: PathBuf) {
        self.terminals.queue_input(
            pane_id,
            Box::new(PendingRun {
                script,
                deadline: Instant::now() + PROMPT_TIMEOUT,
                again: false,
                restart: None,
                ended_before: None,
            }),
        );
    }

    /// Runs the command again in the Tab it ran in, once the shell is back at its prompt.
    pub(super) fn queue_run_again(
        &mut self,
        pane_id: PaneId,
        script: PathBuf,
        restart: Option<RunRestart>,
    ) {
        let wait = if restart.is_some() {
            RESTART_TIMEOUT
        } else {
            PROMPT_TIMEOUT
        };
        self.terminals.queue_input(
            pane_id,
            Box::new(PendingRun {
                script,
                deadline: Instant::now() + wait,
                again: true,
                restart,
                ended_before: None,
            }),
        );
    }

    /// Ctrl+C to the program in the Pane, as the person would press it.
    pub(super) fn interrupt(&self, pane_id: PaneId) {
        let Some(terminal) = self.terminals.get(pane_id) else {
            return;
        };
        let control = condr_core::TerminalModifiers {
            control: true,
            ..Default::default()
        };
        if let Err(error) = terminal.execute(TerminalCommand::Key {
            key: condr_core::TerminalKey::Character("c".into()),
            modifiers: control,
            kind: condr_core::TerminalKeyEventKind::Press,
        }) {
            tracing::warn!(%error, "could not interrupt the run configuration's command");
        }
    }
}

impl PendingInput for PendingRun {
    fn kind(&self) -> InputKind {
        InputKind::Run
    }

    fn deadline(&self) -> Instant {
        self.deadline
    }

    fn step(&mut self, probe: &condr_core::TerminalLaunchProbe, typed: bool) -> Step {
        let (ended, _, announced) = probe.commands_ended();
        if self.again && !announced {
            // Condr cannot tell the command ended: showing its Tab is all Run does.
            Step::Drop
        } else if typed && !self.again {
            Step::Fail("keys reached the Pane first".into())
        } else if Instant::now() >= self.deadline {
            Step::Expired
        } else {
            match probe.readiness() {
                ShellReadiness::Ready(shell) => {
                    match condr_core::script_command(&shell, &self.script) {
                        Ok(line) => {
                            self.ended_before = announced.then_some(ended);
                            Step::Type(line)
                        }
                        Err(error) => Step::Fail(error.to_string()),
                    }
                }
                ShellReadiness::Starting | ShellReadiness::Busy => Step::Wait,
            }
        }
    }

    fn finish(
        self: Box<Self>,
        state: &mut RuntimeState,
        pane_id: PaneId,
        end: End,
    ) -> Option<Then> {
        let reason = match end {
            End::Typed => {
                if let Some(ended) = self.ended_before {
                    state.terminals.run_typed(pane_id, ended);
                }
                return None;
            }
            End::Refused => return None,
            End::Expired => {
                if let Some(restart) = self.restart {
                    let script = self.script;
                    return Some(Box::new(move |state, lifecycle| {
                        restart_in_new_tab(state, lifecycle, restart, script);
                    }));
                }
                "the shell did not reach its prompt in 30 seconds".into()
            }
            End::Failed(reason) => reason,
        };
        let plain = plain_command(&self.script);
        state.print_in_pane(
            pane_id,
            &format!("Condr did not run the command: {reason}. Run: {plain}"),
        );
        None
    }
}

/// Closes the Tab whose command would not stop and runs it in a new one, as IDEA's Rerun
/// ends a process its stop request did not.
fn restart_in_new_tab(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    restart: RunRestart,
    script: PathBuf,
) {
    let RunRestart {
        workspace_id,
        tab_id,
        name,
    } = restart;
    let layouts = Layouts::own(state, lifecycle);
    let restarted = layouts
        .apply(LayoutCommand::CloseTab { tab_id })
        .and_then(|_| layouts.commit(|state| open_run_tab(state, workspace_id, name, script)));
    if let Err(error) = restarted {
        tracing::warn!(%error, "could not restart the run configuration in a new Tab");
    }
}
