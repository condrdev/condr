//! Ending an agent CLI with everything it started (ADR 0115). Killing its process group is
//! not enough: Claude Code and Codex run commands in sessions of their own, which go on
//! when their agent is killed, though each takes them along when it is asked to end.

use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

#[cfg(unix)]
use sysinfo::Signal;
use sysinfo::{Pid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

use super::*;

/// How long processes get to be gone after a kill, which none can refuse.
const KILL_GRACE: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(20);

/// A process as a later Server can find it again: by its PID, and by when it started, since
/// the PID may have gone to another by then.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessIdentity {
    pub pid: u32,
    /// Seconds since the epoch.
    pub started_at: u64,
}

impl ProcessIdentity {
    /// The process that runs under `pid` now, which one that has ended and waits for its
    /// parent to notice does not.
    pub fn of(pid: u32) -> Option<Self> {
        let pid = sysinfo::Pid::from_u32(pid);
        let mut system = sysinfo::System::new();
        system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&[pid]),
            true,
            sysinfo::ProcessRefreshKind::nothing(),
        );
        let process = system.process(pid)?;
        (process.status() != ProcessStatus::Zombie).then(|| Self {
            pid: pid.as_u32(),
            started_at: process.start_time(),
        })
    }
}

impl ProcessTree {
    /// The child as [`end_left_behind`] takes it, should this process not live to end it.
    pub fn identity(&self) -> Option<ProcessIdentity> {
        ProcessIdentity::of(self.child.id())
    }

    /// Asks the child to end, gives it `grace`, then kills whatever is left of it and of
    /// what it started, and says which of that is still there. On Windows, which has no
    /// SIGTERM, its input closing is what asks it, so a caller that took it drops it before.
    /// Elsewhere it stays open: a command whose own parent had already ended cannot be found,
    /// and one that ends as its input closes would leave its own behind.
    pub fn end(&mut self, grace: Duration) -> io::Result<()> {
        #[cfg(unix)]
        {
            let root = self.identity();
            let result = match root {
                Some(root) => {
                    let child = &mut self.child;
                    end_family(root, grace, || matches!(child.try_wait(), Ok(Some(_))))
                }
                None => Ok(()),
            };
            // What stayed in its group goes even if its parents left first.
            self.kill();
            result
        }
        #[cfg(windows)]
        {
            drop(self.child.stdin.take());
            let deadline = Instant::now() + grace;
            while self.child.try_wait()?.is_none() && Instant::now() < deadline {
                std::thread::sleep(POLL);
            }
            self.kill();
            let Some(job) = &self.job else {
                return Ok(());
            };
            let deadline = Instant::now() + KILL_GRACE;
            while job.active_processes()? > 0 {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!("still running after a kill: {:?}", job.process_ids()?),
                    ));
                }
                std::thread::sleep(POLL);
            }
            Ok(())
        }
    }
}

/// Ends a process an earlier Server started and did not live to end, unless its PID is
/// another's by now. On Windows its Job ended it with that Server.
pub fn end_left_behind(process: ProcessIdentity, grace: Duration) -> io::Result<()> {
    #[cfg(unix)]
    {
        if ProcessIdentity::of(process.pid) != Some(process) {
            return Ok(());
        }
        end_family(process, grace, || {
            ProcessIdentity::of(process.pid) != Some(process)
        })
    }
    #[cfg(windows)]
    {
        let _ = (process, grace);
        Ok(())
    }
}

/// Asks `root` alone to end, since ending its commands is its own affair, then kills what is
/// left of its family. `gone` says whether `root` has ended, and reaps it if it is a child.
#[cfg(unix)]
fn end_family(
    root: ProcessIdentity,
    grace: Duration,
    mut gone: impl FnMut() -> bool,
) -> io::Result<()> {
    let root = OwnedProcess {
        pid: Pid::from_u32(root.pid),
        started_at: root.started_at,
    };
    let mut family = vec![root];
    let table = process_table();
    record_family(&table, &mut family);
    signal_processes(&table, &[root], Signal::Term);
    let deadline = Instant::now() + grace;
    while !gone() && Instant::now() < deadline {
        std::thread::sleep(POLL);
    }

    let deadline = Instant::now() + KILL_GRACE;
    loop {
        // Again each time: what is left may have started more since.
        let table = process_table();
        record_family(&table, &mut family);
        let left = family
            .iter()
            .copied()
            .filter(|process| runs(&table, *process))
            .collect::<Vec<_>>();
        // In this order: a child just killed is reaped here and not counted as left.
        if gone() && left.iter().all(|process| *process == root) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            let left = left
                .iter()
                .filter_map(|process| table.process(process.pid))
                .map(|process| format!("{} {}", process.pid(), process.name().to_string_lossy()))
                .collect::<Vec<_>>();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("still running after a kill: {}", left.join(", ")),
            ));
        }
        signal_processes(&table, &left, Signal::Kill);
        std::thread::sleep(POLL);
    }
}

/// Adds every process a member of `family` started, however far down. What a member that
/// has ended started is no longer told apart, so this runs before each signal.
#[cfg(unix)]
pub(crate) fn record_family(table: &System, family: &mut Vec<OwnedProcess>) {
    let identity = |pid: Pid| {
        table.process(pid).map(|process| OwnedProcess {
            pid,
            started_at: process.start_time(),
        })
    };
    for pid in table.processes().keys() {
        let Some(process) = identity(*pid).filter(|process| !family.contains(process)) else {
            continue;
        };
        let mut ancestors = vec![*pid];
        for _ in 0..32 {
            let last = ancestors[ancestors.len() - 1];
            let Some(parent) = table.process(last).and_then(|process| process.parent()) else {
                break;
            };
            if identity(parent).is_some_and(|parent| family.contains(&parent)) {
                if !ancestors.into_iter().any(is_shared_server) {
                    family.push(process);
                }
                break;
            }
            ancestors.push(parent);
        }
    }
}

/// Whether it is the server all of the user's Codex terminals share, or what keeps that up to
/// date: the first terminal started it, and it goes on for the others (ADR 0115).
fn is_shared_server(pid: Pid) -> bool {
    #[cfg(unix)]
    {
        let leads = nix::unistd::Pid::from_raw(pid.as_u32().cast_signed());
        if nix::unistd::getsid(Some(leads)) != Ok(leads) {
            return false;
        }
    }
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    system.process(pid).is_some_and(|process| {
        let has = |wanted: &str| process.cmd().iter().any(|arg| arg == wanted);
        let program = process
            .cmd()
            .first()
            .and_then(|arg| Path::new(arg).file_stem());
        program.is_some_and(|name| name == "codex")
            && has("app-server")
            && (has("--listen") || has("daemon"))
    })
}

/// Whether Codex's terminals share a server now.
pub fn shared_server_runs() -> bool {
    process_table()
        .processes()
        .keys()
        .copied()
        .any(is_shared_server)
}

/// Whether `process` still runs. One that ended and waits for its parent to notice does not.
#[cfg(unix)]
pub(crate) fn runs(table: &System, process: OwnedProcess) -> bool {
    table.process(process.pid).is_some_and(|running| {
        running.start_time() == process.started_at && running.status() != ProcessStatus::Zombie
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    const ROLE: &str = "CONDR_ENDING_TEST_ROLE";
    const FILE: &str = "CONDR_ENDING_TEST_FILE";

    /// The agent of the tests below, and the command it runs in a session of its own.
    #[test]
    #[ignore = "started by the tests below"]
    fn agent_fixture() {
        let role = std::env::var(ROLE).unwrap();
        if role == "command" {
            nix::unistd::setsid().unwrap();
            let file = PathBuf::from(std::env::var(FILE).unwrap());
            // Whole or not there: the test reads it as soon as it appears.
            let partial = file.with_extension("partial");
            std::fs::write(&partial, std::process::id().to_string()).unwrap();
            std::fs::rename(partial, file).unwrap();
        } else {
            let file = std::env::var(FILE).unwrap();
            let _ = fixture("command", Path::new(&file)).status();
        }
        std::thread::sleep(Duration::from_secs(60));
    }

    const FIXTURE: &str = "process_tree::ending::tests::agent_fixture";

    fn fixture(role: &str, file: &Path) -> Command {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", FIXTURE, "--ignored"])
            .env(ROLE, role)
            .env(FILE, file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    /// Starts an agent and gives it with the command it runs, once that runs.
    fn started(name: &str, stubborn: bool) -> (ProcessTree, ProcessIdentity) {
        let file = std::env::temp_dir().join(format!("condr-ending-{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let mut agent = fixture("agent", &file);
        if stubborn {
            // A signal ignored stays ignored in what the shell becomes.
            let mut shell = Command::new("sh");
            shell
                .args(["-c", "trap '' TERM; exec \"$0\" \"$@\""])
                .arg(agent.get_program())
                .args(agent.get_args())
                .envs(
                    agent
                        .get_envs()
                        .filter_map(|(key, value)| Some((key, value?))),
                )
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            agent = shell;
        }
        let tree = ProcessTree::spawn(&mut agent).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let pid = loop {
            if let Ok(pid) = std::fs::read_to_string(&file) {
                break pid.parse().unwrap();
            }
            assert!(Instant::now() < deadline, "the command did not start");
            std::thread::sleep(POLL);
        };
        std::fs::remove_file(file).unwrap();
        (tree, ProcessIdentity::of(pid).unwrap())
    }

    /// What the hook looks for and must not find (ADR 0115).
    #[test]
    fn an_agent_started_apart_leads_a_session_without_a_terminal() {
        let mut command = Command::new("sh");
        command.args(["-c", "read -r line"]).stdin(Stdio::piped());
        let mut agent = ProcessTree::spawn_apart(&mut command).unwrap();
        let pid = nix::unistd::Pid::from_raw(agent.child().id() as i32);
        assert_eq!(nix::unistd::getsid(Some(pid)), Ok(pid));
        assert_eq!(nix::unistd::getpgid(Some(pid)), Ok(pid));
        agent.end(Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn a_command_in_a_session_of_its_own_ends_with_its_agent() {
        let (mut agent, command) = started("session", false);
        agent.end(Duration::from_secs(5)).unwrap();
        assert_ne!(ProcessIdentity::of(command.pid), Some(command));
    }

    #[test]
    fn an_agent_that_ignores_the_signal_is_killed_with_what_it_started() {
        let (mut agent, command) = started("stubborn", true);
        let grace = Duration::from_millis(300);
        let asked = Instant::now();
        agent.end(grace).unwrap();
        assert!(asked.elapsed() >= grace, "it did not ignore the signal");
        assert_ne!(ProcessIdentity::of(command.pid), Some(command));
    }

    #[test]
    fn a_process_left_behind_is_ended_and_its_pids_next_owner_is_not() {
        let (mut agent, command) = started("left", false);
        let identity = agent.identity().unwrap();
        let another = ProcessIdentity {
            started_at: identity.started_at + 1,
            ..identity
        };
        end_left_behind(another, Duration::ZERO).unwrap();
        assert_eq!(agent.identity(), Some(identity), "another process");

        // Its parent, here this test, may take its time to notice.
        end_left_behind(identity, Duration::from_secs(5)).unwrap();
        assert_eq!(agent.identity(), None);
        agent.child().wait().unwrap();
        assert_ne!(ProcessIdentity::of(command.pid), Some(command));
    }
}
