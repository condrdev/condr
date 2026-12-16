//! What the Server types into a Pane's shell on its own, once the shell is at its prompt
//! (ADR 0059): a clone (`clones`), a new worktree's setup (`worktrees`), a run
//! configuration's command (`run_configurations`), an Agent's resume (`agents`). Each
//! Pane's running Terminal holds its own first-in, first-out queue, so a Terminal that ends
//! or is replaced takes what was waiting with it; the Pane's probe drives the queue
//! (`drive`), deciding off the Session lock and typing under it. An Agent started on
//! request waits for its shell in its caller instead (`launch`), and types through the
//! same `type_into`.

use super::*;
use condr_core::TerminalLaunchProbe;

/// How long a new shell has to reach its prompt before the Pane gets the command to run
/// instead (ADR 0059).
pub(super) const PROMPT_TIMEOUT: Duration = Duration::from_secs(30);

/// One line waiting for a Pane's shell. A Pane holds at most one of each kind; a new one
/// takes the old one's place.
pub(super) trait PendingInput: Send {
    fn kind(&self) -> InputKind;

    /// Until when a full input queue is tried again.
    fn deadline(&self) -> Instant;

    /// Off the lock, from the shell as `probe` sees it and whether keys reached the Pane
    /// first: what to do now.
    fn step(&mut self, probe: &TerminalLaunchProbe, typed: bool) -> Step;

    /// Under the lock, just before typing: whether it still may, doing what goes with it.
    fn typing(&mut self, _state: &RuntimeState, _pane_id: PaneId) -> bool {
        true
    }

    /// Under the lock, once it ended; what it returns runs after the lock is released.
    fn finish(self: Box<Self>, state: &mut RuntimeState, pane_id: PaneId, end: End)
    -> Option<Then>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InputKind {
    Clone,
    Setup,
    Run,
    Resume,
}

pub(super) enum Step {
    /// Not yet: the shell is starting or busy.
    Wait,
    Type(String),
    Fail(String),
    /// Its time ran out.
    Expired,
    /// Nothing to do any more, and nothing to say.
    Drop,
}

pub(super) enum End {
    Typed,
    Failed(String),
    Expired,
    /// `typing` turned it away.
    Refused,
}

/// Work an ended input leaves for after the lock, as a restart through `Layouts`.
pub(super) type Then = Box<dyn FnOnce(&Arc<Mutex<RuntimeState>>, &Arc<ServerLifecycle>) + Send>;

/// Why a line did not reach the Pane's shell.
pub(super) enum TypeError {
    /// The Terminal ended or another took its place.
    Gone,
    /// Its input queue is full for a moment.
    Full,
    Failed(String),
}

/// Under the lock: types `line` into the Pane's running Terminal `instance`.
pub(super) fn type_into(
    state: &RuntimeState,
    pane_id: PaneId,
    instance: u64,
    line: &str,
) -> Result<(), TypeError> {
    let Some((_, terminal)) = state
        .terminals
        .running(pane_id)
        .filter(|(running, _)| *running == instance)
    else {
        return Err(TypeError::Gone);
    };
    terminal.submit(line).map_err(|error| {
        if error.kind() == io::ErrorKind::WouldBlock {
            TypeError::Full
        } else {
            TypeError::Failed(error.to_string())
        }
    })
}

/// Moves the Pane's queue on from its probe, first in first, and says whether anything
/// still waits.
pub(super) fn drive(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    pane_id: PaneId,
    instance: u64,
) -> bool {
    loop {
        let Some((mut input, probe, typed)) = state
            .lock()
            .or_abort()
            .terminals
            .take_input(pane_id, instance)
        else {
            return false;
        };
        let step = input.step(&probe, typed);
        let then = {
            let mut state = state.lock().or_abort();
            if !state.terminals.is_current(pane_id, instance) {
                return false;
            }
            let end = match step {
                Step::Wait => {
                    state.terminals.return_input(pane_id, input);
                    return true;
                }
                Step::Drop => {
                    state.terminals.input_ended(pane_id);
                    continue;
                }
                Step::Fail(reason) => End::Failed(reason),
                Step::Expired => End::Expired,
                Step::Type(_) if !input.typing(&state, pane_id) => End::Refused,
                Step::Type(line) => match type_into(&state, pane_id, instance, &line) {
                    Ok(()) => End::Typed,
                    Err(TypeError::Full) if Instant::now() < input.deadline() => {
                        state.terminals.return_input(pane_id, input);
                        return true;
                    }
                    Err(TypeError::Full) => {
                        End::Failed(io::Error::from(io::ErrorKind::WouldBlock).to_string())
                    }
                    Err(TypeError::Failed(reason)) => End::Failed(reason),
                    Err(TypeError::Gone) => return false,
                },
            };
            state.terminals.input_ended(pane_id);
            input.finish(&mut state, pane_id, end)
        };
        if let Some(then) = then {
            then(state, lifecycle);
        }
    }
}
