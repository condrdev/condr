//! The OS process table as far as ending processes reads it: who started whom, and when.

#[cfg(unix)]
use sysinfo::Signal;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// A fresh process table with only pids, names, parents and start times: the shutdown
/// path polls it several times per signal, and a full `System::new_all()` (CPU, memory,
/// every process's cmd, env and cwd) costs more than the handled-signal grace itself.
pub(crate) fn process_table() -> System {
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    system
}

/// A process, told from a later one given its PID by when it started.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct OwnedProcess {
    pub(crate) pid: Pid,
    pub(crate) started_at: u64,
}

/// Only the processes already known to belong to the tree, for a cheap exit poll.
#[cfg(unix)]
pub(crate) fn owned_process_table(owned: &[OwnedProcess]) -> System {
    let pids = owned.iter().map(|process| process.pid).collect::<Vec<_>>();
    let mut system = System::new();
    if !pids.is_empty() {
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing(),
        );
    }
    system
}

#[cfg(unix)]
pub(crate) fn signal_processes(system: &System, owned: &[OwnedProcess], signal: Signal) {
    for owned_process in owned {
        let _ = system
            .process(owned_process.pid)
            .filter(|process| process.start_time() == owned_process.started_at)
            .and_then(|process| process.kill_with(signal));
    }
}

pub(crate) fn descendant_depth(system: &System, pid: Pid, ancestor: Pid) -> Option<usize> {
    descendant_depth_by(pid, ancestor, |pid| {
        system
            .process(pid)
            .map(|process| (process.parent(), process.start_time()))
    })
}

/// Windows keeps a dead parent's PID on its children and soon hands the PID to a new
/// process, which then looks like the parent of an unrelated orphan. A parent that
/// started after its child is that stranger, so the chain stops there.
pub(crate) fn descendant_depth_by<P: Copy + Eq>(
    mut pid: P,
    ancestor: P,
    process: impl Fn(P) -> Option<(Option<P>, u64)>,
) -> Option<usize> {
    for depth in 0..32 {
        if pid == ancestor {
            return Some(depth);
        }
        let (parent, started_at) = process(pid)?;
        let parent = parent?;
        if process(parent).is_some_and(|(_, parent_started_at)| parent_started_at > started_at) {
            return None;
        }
        pid = parent;
    }
    None
}
