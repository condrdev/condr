//! A child process that, stopped, takes what it started with it: its own process group on
//! Unix, a Job on Windows. A shell killed alone leaves its children running, holding its
//! output open, as a teardown's `docker compose` or a fetch's `ssh` would.

#[cfg(windows)]
mod job;
mod table;

use std::ffi::OsStr;
use std::io::{self, Read as _};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

#[cfg(windows)]
pub(crate) use job::Job;
pub(crate) use table::*;

pub struct ProcessTree {
    pub(crate) child: Child,
    /// Closing it ends whatever is still in it, so on Windows nothing the child left
    /// running outlives this.
    #[cfg(windows)]
    pub(crate) job: Option<Job>,
}

impl ProcessTree {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            command.process_group(0);
        }
        let child = command.spawn()?;
        // shortcut: a process the child starts before it joins the Job escapes it; spawn
        // suspended if a script that forks at once ever outlives its kill.
        #[cfg(windows)]
        let job = {
            use std::os::windows::io::AsRawHandle as _;
            Job::new()
                .and_then(|job| job.assign(child.as_raw_handle()).map(|()| job))
                .inspect_err(|error| tracing::warn!("cannot put a child in a Job: {error}"))
                .ok()
        };
        Ok(Self {
            child,
            #[cfg(windows)]
            job,
        })
    }

    /// Spawns an agent CLI (ADR 0115) in a session of its own, without a controlling
    /// terminal. On Windows it runs only once it is in its Job, which ends it with this
    /// process however that ends, so without one it does not start.
    pub fn spawn_apart(command: &mut Command) -> io::Result<Self> {
        #[cfg(unix)]
        {
            use std::sync::{Mutex, PoisonError};
            // macOS makes a pipe and closes it on exec in two steps, so a child forked between
            // them keeps the pipes of this one open for as long as it runs, and its start
            // would wait for that.
            static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
            let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(Self {
                child: without_terminal(command).spawn()?,
            })
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle as _;
            use std::os::windows::process::CommandExt as _;
            use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};
            let job = Job::new()?;
            let child = command
                .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
                .spawn()?;
            let mut tree = Self {
                child,
                job: Some(job),
            };
            let started = tree
                .job
                .as_ref()
                .map_or(Ok(()), |job| job.assign(tree.child.as_raw_handle()))
                .and_then(|()| job::resume(tree.child.id()));
            if let Err(error) = started {
                tree.kill();
                return Err(error);
            }
            Ok(tree)
        }
    }

    pub fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Waits for the child to end; `None` when `timeout` passed first, which kills the tree.
    pub fn wait_for(&mut self, timeout: Duration) -> io::Result<Option<ExitStatus>> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.child.try_wait()? {
                Some(status) => return Ok(Some(status)),
                None if Instant::now() >= deadline => {
                    self.kill();
                    return Ok(None);
                }
                None => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    /// Ends the child and what it started, then reaps it.
    pub fn kill(&mut self) {
        #[cfg(unix)]
        {
            use nix::sys::signal::{Signal, killpg};
            use nix::unistd::Pid;
            let _ = killpg(Pid::from_raw(self.child.id() as i32), Signal::SIGKILL);
        }
        #[cfg(windows)]
        if let Some(job) = &self.job {
            let _ = job.terminate();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// To be called before anything that forks. On macOS a fork while another thread sets up
/// libnotify, as whatever first asks for the time zone does, leaves a child that crashes
/// before it runs anything; this waits for that, or does it.
#[cfg(unix)]
#[allow(unsafe_code)] // The library is only there as C.
pub(crate) fn before_fork() {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            safe fn notify_is_valid_token(token: std::ffi::c_int) -> bool;
        }
        notify_is_valid_token(0);
    }
}

/// Has `command` run in a session of its own, with no terminal to take over.
#[cfg(unix)]
#[allow(unsafe_code)] // `pre_exec` has no safe form, and std's `setsid` is not stable.
pub fn without_terminal(command: &mut Command) -> &mut Command {
    use std::os::unix::process::CommandExt as _;
    before_fork();
    // SAFETY: between fork and exec the closure only calls `setsid`, which is
    // async-signal-safe and changes nothing but the child.
    unsafe { command.pre_exec(|| nix::unistd::setsid().map(drop).map_err(Into::into)) }
}

/// What a tool that ends by itself printed; `None` when it is not installed, failed, or
/// took longer than `timeout`, which ends it.
pub(crate) fn output(program: &OsStr, args: &[&str], timeout: Duration) -> Option<String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // The Server runs without a console; a console child would pop up a window.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut tree = ProcessTree::spawn(&mut command).ok()?;
    let mut stdout = tree.child().stdout.take()?;
    // Read as it runs: a full pipe would stop it.
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stdout.read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    });
    let status = tree.wait_for(timeout).ok()??;
    status.success().then(|| reader.join().ok()).flatten()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A group chat starts several Agents at once.
    #[test]
    fn children_started_at_once_do_not_hold_up_each_others_start() {
        let started: Vec<_> = (0..24)
            .map(|_| {
                std::thread::spawn(|| {
                    ProcessTree::spawn_apart(Command::new("sleep").arg("30")).unwrap()
                })
            })
            .collect();
        for thread in started {
            let mut tree = thread.join().unwrap();
            assert!(
                tree.child.try_wait().unwrap().is_none(),
                "it waited for another"
            );
            tree.child.kill().unwrap();
            tree.child.wait().unwrap();
        }
    }
}
