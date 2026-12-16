//! What the Server keeps of each Pane's Terminal: the runtime through running, closing and
//! exited, the instance that names the running one and what waits to be typed into it
//! (`pane_input`), its latest view, and what it reported of itself (title, progress, a
//! running command, a bell no one has looked at). Nothing else reaches these; a Pane's
//! whole entry goes when the Pane closes.

use super::pane_input::{InputKind, PendingInput};
use super::*;
use condr_core::TerminalLaunchProbe;
use std::collections::VecDeque;

pub(super) struct Terminals {
    panes: std::collections::HashMap<PaneId, PaneTerminal>,
    next_instance: u64,
}

#[derive(Default)]
struct PaneTerminal {
    lifecycle: Lifecycle,
    view: Option<LatestTerminalView>,
    title: Option<String>,
    progress: Option<TerminalProgress>,
    command_running: bool,
    attention: bool,
}

#[derive(Default)]
enum Lifecycle {
    /// None started yet, or the stopping Server took it.
    #[default]
    None,
    Running {
        runtime: TerminalRuntime,
        instance: u64,
        input: InputQueue,
    },
    /// Taken out to end off the lock; `exited` when its program had already ended.
    Closing { exited: bool },
    /// Its program ended; the runtime stays for its last view and its scrollback.
    Exited { runtime: TerminalRuntime },
}

/// What waits to be typed into a running Terminal, first in first.
#[derive(Default)]
struct InputQueue {
    waiting: VecDeque<Box<dyn PendingInput>>,
    /// The kind `take_input` took out, until it goes back or ends.
    taken: Option<InputKind>,
    /// How many commands the shell had said ended when a run configuration's command was
    /// typed: it runs until the shell says another did, since the shell tells its start
    /// only a moment after it is typed (ADR 0088).
    run_typed: Option<u64>,
}

/// Where a Pane's Terminal is; a Pane that has none has no phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TerminalPhase {
    Running,
    /// Being stopped; it may start again, as after a worktree removal that failed.
    Closing,
    /// Its program ended, whether or not it is also being stopped.
    Exited,
}

impl Terminals {
    pub(super) fn new() -> Self {
        Self {
            panes: std::collections::HashMap::new(),
            next_instance: 1,
        }
    }

    /// `runtime` becomes the Pane's running Terminal, with a fresh instance and its view;
    /// whatever ran there before is gone. What the last one reported stays until the
    /// caller clears it, since clearing is published.
    pub(super) fn install(&mut self, pane_id: PaneId, runtime: TerminalRuntime) -> u64 {
        let instance = self.next_instance;
        self.next_instance = self.next_instance.wrapping_add(1).max(1);
        let mut view = runtime.view();
        let hyperlinks = TerminalHyperlinkBudget::new(&mut view);
        let pane = self.panes.entry(pane_id).or_default();
        pane.view = Some(LatestTerminalView {
            view: Arc::new(view),
            hyperlinks,
            producer_frame: None,
        });
        pane.lifecycle = Lifecycle::Running {
            runtime,
            instance,
            input: InputQueue::default(),
        };
        instance
    }

    /// `input` waits for the Pane's running Terminal, in place of one of its kind; a Pane
    /// with none drops it.
    pub(super) fn queue_input(&mut self, pane_id: PaneId, input: Box<dyn PendingInput>) {
        let Some(queue) = self.input_mut(pane_id) else {
            return;
        };
        match queue
            .waiting
            .iter_mut()
            .find(|queued| queued.kind() == input.kind())
        {
            Some(queued) => *queued = input,
            None => queue.waiting.push_back(input),
        }
    }

    /// The first input waiting for the running Terminal `instance`, taken out to be
    /// looked at off the lock, with the shell's probe and whether keys reached it first.
    /// It still counts as waiting until `return_input` or `input_ended`.
    pub(super) fn take_input(
        &mut self,
        pane_id: PaneId,
        instance: u64,
    ) -> Option<(Box<dyn PendingInput>, TerminalLaunchProbe, bool)> {
        let Some(PaneTerminal {
            lifecycle:
                Lifecycle::Running {
                    runtime,
                    instance: running,
                    input,
                },
            ..
        }) = self.panes.get_mut(&pane_id)
        else {
            return None;
        };
        if *running != instance {
            return None;
        }
        let first = input.waiting.pop_front()?;
        input.taken = Some(first.kind());
        Some((first, runtime.launch_probe(), runtime.typed()))
    }

    /// An input taken out goes back first, unless one of its kind took its place.
    pub(super) fn return_input(&mut self, pane_id: PaneId, input: Box<dyn PendingInput>) {
        let Some(queue) = self.input_mut(pane_id) else {
            return;
        };
        queue.taken = None;
        if !queue
            .waiting
            .iter()
            .any(|queued| queued.kind() == input.kind())
        {
            queue.waiting.push_front(input);
        }
    }

    /// The input taken out ended.
    pub(super) fn input_ended(&mut self, pane_id: PaneId) {
        if let Some(queue) = self.input_mut(pane_id) {
            queue.taken = None;
        }
    }

    /// Whether an input of `kind` waits for the Pane's running Terminal.
    pub(super) fn has_input(&self, pane_id: PaneId, kind: InputKind) -> bool {
        matches!(
            self.panes.get(&pane_id).map(|pane| &pane.lifecycle),
            Some(Lifecycle::Running { input, .. })
                if input.taken == Some(kind)
                    || input.waiting.iter().any(|queued| queued.kind() == kind)
        )
    }

    /// A run configuration's command was typed into the Pane's running Terminal, whose
    /// shell had said `ended` commands ended.
    pub(super) fn run_typed(&mut self, pane_id: PaneId, ended: u64) {
        if let Some(queue) = self.input_mut(pane_id) {
            queue.run_typed = Some(ended);
        }
    }

    /// Whether a command runs in the Pane as far as its shell has said, or a run
    /// configuration's command waits for it or was typed and has not ended (ADR 0088).
    pub(super) fn runs_command(&self, pane_id: PaneId) -> bool {
        self.command_running(pane_id)
            || self.has_input(pane_id, InputKind::Run)
            || matches!(
                self.panes.get(&pane_id).map(|pane| &pane.lifecycle),
                Some(Lifecycle::Running { runtime, input, .. })
                    if input.run_typed.is_some_and(|ended| {
                        runtime.launch_probe().commands_ended().0 <= ended
                    })
            )
    }

    /// An input of `kind` no longer waits; one taken out is still looked at, and decides
    /// for itself under the lock.
    pub(super) fn remove_input(&mut self, pane_id: PaneId, kind: InputKind) {
        if let Some(queue) = self.input_mut(pane_id) {
            queue.waiting.retain(|queued| queued.kind() != kind);
        }
    }

    fn input_mut(&mut self, pane_id: PaneId) -> Option<&mut InputQueue> {
        match &mut self.panes.get_mut(&pane_id)?.lifecycle {
            Lifecycle::Running { input, .. } => Some(input),
            _ => None,
        }
    }

    /// The running Terminal `instance` comes out to end off the lock; the Pane is closing.
    pub(super) fn take_running(
        &mut self,
        pane_id: PaneId,
        instance: u64,
    ) -> Option<TerminalRuntime> {
        if !self.is_current(pane_id, instance) {
            return None;
        }
        self.take(pane_id).map(|(runtime, _)| runtime)
    }

    /// Whatever runtime the Pane has comes out to end off the lock, with whether its
    /// program had already ended; the Pane is closing.
    pub(super) fn take(&mut self, pane_id: PaneId) -> Option<(TerminalRuntime, bool)> {
        let pane = self.panes.get_mut(&pane_id)?;
        let (runtime, exited) = match std::mem::take(&mut pane.lifecycle) {
            Lifecycle::Running { runtime, .. } => (runtime, false),
            Lifecycle::Exited { runtime } => (runtime, true),
            other => {
                pane.lifecycle = other;
                return None;
            }
        };
        pane.lifecycle = Lifecycle::Closing { exited };
        Some((runtime, exited))
    }

    /// An ended `runtime` comes back as the exited Terminal of a Pane that has no runtime
    /// (the caller checks `get`), and says whether that is news.
    pub(super) fn exited(&mut self, pane_id: PaneId, runtime: TerminalRuntime) -> bool {
        debug_assert!(self.get(pane_id).is_none(), "the Pane has a runtime again");
        let pane = self.panes.entry(pane_id).or_default();
        let news = !matches!(pane.lifecycle, Lifecycle::Closing { exited: true });
        pane.lifecycle = Lifecycle::Exited { runtime };
        news
    }

    /// The Pane closed: all that was kept of it goes, its runtime coming back to end off
    /// the lock.
    pub(super) fn pane_closed(&mut self, pane_id: PaneId) -> Option<TerminalRuntime> {
        match self.panes.remove(&pane_id)?.lifecycle {
            Lifecycle::Running { runtime, .. } | Lifecycle::Exited { runtime } => Some(runtime),
            Lifecycle::None | Lifecycle::Closing { .. } => None,
        }
    }

    /// The Server stops: every runtime comes out to close, and none counts as running.
    pub(super) fn take_all(&mut self) -> std::collections::HashMap<PaneId, TerminalRuntime> {
        self.panes
            .iter_mut()
            .filter_map(
                |(&pane_id, pane)| match std::mem::take(&mut pane.lifecycle) {
                    Lifecycle::Running { runtime, .. } | Lifecycle::Exited { runtime } => {
                        Some((pane_id, runtime))
                    }
                    other => {
                        pane.lifecycle = other;
                        None
                    }
                },
            )
            .collect()
    }

    /// The Pane's runtime, running or exited.
    pub(super) fn get(&self, pane_id: PaneId) -> Option<&TerminalRuntime> {
        match &self.panes.get(&pane_id)?.lifecycle {
            Lifecycle::Running { runtime, .. } | Lifecycle::Exited { runtime } => Some(runtime),
            Lifecycle::None | Lifecycle::Closing { .. } => None,
        }
    }

    /// Every Pane's runtime, running or exited.
    pub(super) fn iter(&self) -> impl Iterator<Item = (PaneId, &TerminalRuntime)> {
        self.panes
            .iter()
            .filter_map(|(&pane_id, pane)| match &pane.lifecycle {
                Lifecycle::Running { runtime, .. } | Lifecycle::Exited { runtime } => {
                    Some((pane_id, runtime))
                }
                Lifecycle::None | Lifecycle::Closing { .. } => None,
            })
    }

    /// The Pane's running Terminal and its instance.
    pub(super) fn running(&self, pane_id: PaneId) -> Option<(u64, &TerminalRuntime)> {
        match &self.panes.get(&pane_id)?.lifecycle {
            Lifecycle::Running {
                runtime, instance, ..
            } => Some((*instance, runtime)),
            _ => None,
        }
    }

    /// Every running Terminal, with its Pane and instance.
    pub(super) fn all_running(&self) -> impl Iterator<Item = (PaneId, u64, &TerminalRuntime)> {
        self.panes
            .iter()
            .filter_map(|(&pane_id, pane)| match &pane.lifecycle {
                Lifecycle::Running {
                    runtime, instance, ..
                } => Some((pane_id, *instance, runtime)),
                _ => None,
            })
    }

    /// Whether `instance` is the Pane's running Terminal.
    pub(super) fn is_current(&self, pane_id: PaneId, instance: u64) -> bool {
        self.running(pane_id)
            .is_some_and(|(running, _)| running == instance)
    }

    pub(super) fn phase(&self, pane_id: PaneId) -> Option<TerminalPhase> {
        match self.panes.get(&pane_id)?.lifecycle {
            Lifecycle::None => None,
            Lifecycle::Running { .. } => Some(TerminalPhase::Running),
            Lifecycle::Closing { exited: false } => Some(TerminalPhase::Closing),
            Lifecycle::Closing { exited: true } | Lifecycle::Exited { .. } => {
                Some(TerminalPhase::Exited)
            }
        }
    }

    /// Whether the Pane's Terminal is closing or has exited.
    pub(super) fn ended(&self, pane_id: PaneId) -> bool {
        matches!(
            self.phase(pane_id),
            Some(TerminalPhase::Closing | TerminalPhase::Exited)
        )
    }

    pub(super) fn view(&self, pane_id: PaneId) -> Option<&LatestTerminalView> {
        self.panes.get(&pane_id)?.view.as_ref()
    }

    pub(super) fn view_mut(&mut self, pane_id: PaneId) -> Option<&mut LatestTerminalView> {
        self.panes.get_mut(&pane_id)?.view.as_mut()
    }

    pub(super) fn set_view(&mut self, pane_id: PaneId, view: LatestTerminalView) {
        self.panes.entry(pane_id).or_default().view = Some(view);
    }

    pub(super) fn title(&self, pane_id: PaneId) -> Option<&str> {
        self.panes.get(&pane_id)?.title.as_deref()
    }

    pub(super) fn progress(&self, pane_id: PaneId) -> Option<TerminalProgress> {
        self.panes.get(&pane_id)?.progress
    }

    pub(super) fn command_running(&self, pane_id: PaneId) -> bool {
        self.panes
            .get(&pane_id)
            .is_some_and(|pane| pane.command_running)
    }

    /// Whether the Pane rang while no Client had it focused, until one focuses it.
    pub(super) fn attention(&self, pane_id: PaneId) -> bool {
        self.panes.get(&pane_id).is_some_and(|pane| pane.attention)
    }

    /// Each setter says whether what the Pane reported changed.
    pub(super) fn set_title(&mut self, pane_id: PaneId, title: Option<String>) -> bool {
        let Some(pane) = self.reporting(pane_id, title.is_some()) else {
            return false;
        };
        std::mem::replace(&mut pane.title, title) != pane.title
    }

    pub(super) fn set_progress(
        &mut self,
        pane_id: PaneId,
        progress: Option<TerminalProgress>,
    ) -> bool {
        self.reporting(pane_id, progress.is_some())
            .is_some_and(|pane| std::mem::replace(&mut pane.progress, progress) != progress)
    }

    pub(super) fn set_command_running(&mut self, pane_id: PaneId, running: bool) -> bool {
        self.reporting(pane_id, running)
            .is_some_and(|pane| std::mem::replace(&mut pane.command_running, running) != running)
    }

    pub(super) fn set_attention(&mut self, pane_id: PaneId, attention: bool) -> bool {
        self.reporting(pane_id, attention)
            .is_some_and(|pane| std::mem::replace(&mut pane.attention, attention) != attention)
    }

    /// The Pane's entry for a report; only one that sets something makes a new entry.
    fn reporting(&mut self, pane_id: PaneId, sets: bool) -> Option<&mut PaneTerminal> {
        if sets {
            Some(self.panes.entry(pane_id).or_default())
        } else {
            self.panes.get_mut(&pane_id)
        }
    }

    /// Forgets what the Pane's last Terminal reported of itself, its title, progress and
    /// running command, returning what subscribers must hear of it.
    pub(super) fn clear_reports(&mut self, pane_id: PaneId) -> Vec<SessionEvent> {
        let Some(pane) = self.panes.get_mut(&pane_id) else {
            return Vec::new();
        };
        let mut events = Vec::new();
        if pane.title.take().is_some() {
            events.push(SessionEvent::TerminalTitleChanged {
                pane_id,
                title: None,
            });
        }
        if pane.progress.take().is_some() {
            events.push(SessionEvent::TerminalProgressChanged {
                pane_id,
                progress: None,
            });
        }
        if std::mem::take(&mut pane.command_running) {
            events.push(SessionEvent::CommandRunningChanged {
                pane_id,
                running: false,
            });
        }
        events
    }
}

#[cfg(test)]
impl Terminals {
    /// How many Panes have a runtime, running or exited.
    pub(super) fn len(&self) -> usize {
        self.iter().count()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Each running Terminal's instance.
    pub(super) fn instances(&self) -> std::collections::HashMap<PaneId, u64> {
        self.all_running()
            .map(|(pane_id, instance, _)| (pane_id, instance))
            .collect()
    }

    #[cfg(target_os = "linux")]
    pub(super) fn get_mut(&mut self, pane_id: PaneId) -> Option<&mut TerminalRuntime> {
        match &mut self.panes.get_mut(&pane_id)?.lifecycle {
            Lifecycle::Running { runtime, .. } | Lifecycle::Exited { runtime } => Some(runtime),
            Lifecycle::None | Lifecycle::Closing { .. } => None,
        }
    }

    /// Renames the running Terminal's instance, so the threads started for it no longer
    /// own it, as a Terminal started again in its place would.
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    pub(super) fn set_instance(&mut self, pane_id: PaneId, to: u64) {
        let Some(PaneTerminal {
            lifecycle: Lifecycle::Running { instance, .. },
            ..
        }) = self.panes.get_mut(&pane_id)
        else {
            panic!("Pane {} has no running Terminal", pane_id.as_u64());
        };
        *instance = to;
    }

    /// Puts a Pane in `phase` as a test needs it: one without a runtime closing, exited or
    /// with none, or a running one exited, keeping its runtime.
    pub(super) fn mark(&mut self, pane_id: PaneId, phase: Option<TerminalPhase>) {
        let pane = self.panes.entry(pane_id).or_default();
        pane.lifecycle = match (std::mem::take(&mut pane.lifecycle), phase) {
            (
                Lifecycle::Running { runtime, .. } | Lifecycle::Exited { runtime },
                Some(TerminalPhase::Exited),
            ) => Lifecycle::Exited { runtime },
            (Lifecycle::Running { .. } | Lifecycle::Exited { .. }, _) => {
                panic!("a test only exits a Pane that has a runtime")
            }
            (_, None) => Lifecycle::None,
            (_, Some(TerminalPhase::Closing)) => Lifecycle::Closing { exited: false },
            (_, Some(TerminalPhase::Exited)) => Lifecycle::Closing { exited: true },
            (_, Some(TerminalPhase::Running)) => panic!("a running Terminal needs a runtime"),
        };
    }
}
