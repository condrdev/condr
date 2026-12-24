//! A child process that, stopped, takes what it started with it: its own process group on
//! Unix, a Job on Windows. A shell killed alone leaves its children running, holding its
//! output open, as a teardown's `docker compose` or a fetch's `ssh` would.

#[cfg(windows)]
mod job;

use std::io;
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

#[cfg(windows)]
pub(crate) use job::Job;

pub struct ProcessTree {
    child: Child,
    /// Closing it ends whatever is still in it, so on Windows nothing the child left
    /// running outlives this.
    #[cfg(windows)]
    job: Option<Job>,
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
