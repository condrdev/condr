//! The `git clone` a Clone Repository types into its new Workspace's first Pane once the
//! shell reaches its prompt (ADR 0059). Nothing about it is in the Snapshot.

use super::pane_input::{End, InputKind, PendingInput, Step, Then};
use super::*;

/// How long a new shell has to reach its prompt before the Pane gets the command to run
/// instead.
const CLONE_PROMPT_TIMEOUT: Duration = Duration::from_secs(30);

struct PendingClone {
    url: String,
    root: PathBuf,
    deadline: Instant,
}

impl RuntimeState {
    pub(super) fn queue_clone(&mut self, pane_id: PaneId, url: String, root: PathBuf) {
        self.terminals.queue_input(
            pane_id,
            Box::new(PendingClone {
                url,
                root,
                deadline: Instant::now() + CLONE_PROMPT_TIMEOUT,
            }),
        );
    }
}

/// Typed once the shell is ready. Keys the person typed first, a shell that never reaches
/// its prompt, or one Condr cannot type into leave the command printed in the Pane instead.
impl PendingInput for PendingClone {
    fn kind(&self) -> InputKind {
        InputKind::Clone
    }

    fn deadline(&self) -> Instant {
        self.deadline
    }

    fn step(&mut self, probe: &condr_core::TerminalLaunchProbe, typed: bool) -> Step {
        if typed {
            Step::Fail("keys reached the Pane first".into())
        } else if Instant::now() >= self.deadline {
            Step::Expired
        } else {
            match probe.readiness() {
                ShellReadiness::Ready(shell) => {
                    match condr_core::clone_command(&shell, &self.url, &self.root) {
                        Ok(line) => Step::Type(line),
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
        let error = match end {
            End::Typed | End::Refused => return None,
            End::Failed(reason) => reason,
            End::Expired => "the shell did not reach its prompt in 30 seconds".into(),
        };
        let message = format!(
            "Could not start the clone: {error}. Run: {}",
            plain_clone_command(&self.url, &self.root)
        );
        state.print_in_pane(pane_id, &message);
        None
    }
}

/// The command as a person would type it: single quotes everywhere but Windows, whose
/// cmd takes only double ones and whose PowerShell takes both.
fn plain_clone_command(url: &str, root: &std::path::Path) -> String {
    let quote = if cfg!(windows) { '"' } else { '\'' };
    format!(
        "git clone -- {quote}{url}{quote} {quote}{}{quote}",
        root.display()
    )
}
