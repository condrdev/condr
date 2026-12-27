use super::*;

#[derive(Clone)]
pub struct TerminalCwdProbe {
    #[cfg(unix)]
    pub(super) master: Option<Weak<Mutex<Box<dyn MasterPty + Send>>>>,
    pub(super) process: ProcessProbe,
    pub(super) last_known_cwd: Arc<Mutex<Option<PathBuf>>>,
    pub(super) reported_cwd: Arc<Mutex<ReportedCwd>>,
}

impl TerminalCwdProbe {
    pub fn cwd(&self) -> Option<PathBuf> {
        self.observe().0
    }

    pub fn observe(&self) -> (Option<PathBuf>, u64) {
        let Ok(mut last_known) = lock_pane(&self.last_known_cwd) else {
            return (None, 0);
        };

        #[cfg(unix)]
        let foreground = self
            .master
            .as_ref()
            .and_then(Weak::upgrade)
            .and_then(|master| self.process.foreground_cwd(&master));
        let Ok(reported) = lock_pane(&self.reported_cwd).map(|reported| reported.clone()) else {
            return (None, 0);
        };
        let reported_generation = reported.generation;
        let reported_cwd = reported.cwd.and_then(existing_absolute_directory);

        #[cfg(unix)]
        let observed = foreground
            .or_else(|| reported_cwd.clone())
            .or_else(|| self.process.cwd());
        #[cfg(not(unix))]
        let observed = reported_cwd.clone().or_else(|| self.process.cwd());
        // The process table names a folder by its real path; the shell's own report and the
        // path the Pane already had keep the link it was reached through, so either wins
        // when it names that folder, and the cwd does not flip between the two.
        let observed = observed.map(|observed| {
            let real = crate::real_path(&observed).ok();
            [reported_cwd.as_ref(), last_known.as_ref()]
                .into_iter()
                .flatten()
                .find(|spelled| {
                    **spelled == observed
                        || real.is_some() && crate::real_path(spelled).ok() == real
                })
                .cloned()
                .unwrap_or(observed)
        });
        let cwd = if let Some(cwd) = observed {
            *last_known = Some(cwd.clone());
            Some(cwd)
        } else {
            last_known.clone().and_then(existing_absolute_directory)
        };
        (cwd, reported_generation)
    }
}

#[derive(Clone)]
pub struct TerminalNoticeProbe {
    pub(super) notices: SharedTerminalNotices,
}

/// What changed since the previous `take`: `title` is `Some` only when the title changed
/// (to the new title, or `None` when it was reset); `bells` counts BELs, collapsed by the caller.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TerminalNoticeBatch {
    pub title: Option<Option<String>>,
    pub bells: u64,
    /// Latest OSC 52 copy payload, including an empty clipboard clear.
    pub clipboard: Option<String>,
    /// The progress, when it changed (ADR 0054).
    pub progress: Option<Option<TerminalProgress>>,
    /// OSC 9 and 777 notifications, oldest first (ADR 0054).
    pub notifications: Vec<TerminalNotification>,
    /// Commands that ran [`LONG_COMMAND`] or longer, oldest first (ADR 0055).
    pub finished_commands: Vec<FinishedCommand>,
    /// Whether a shell command runs now, when that changed (ADR 0088).
    pub command_running: Option<bool>,
}

/// A shell command that ran at least [`LONG_COMMAND`] without an Agent in it, as its
/// shell marked it (OSC 133).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FinishedCommand {
    /// `None` when the shell gave none.
    pub exit_code: Option<i32>,
    pub duration: Duration,
}

/// A desktop notification a program asked for with OSC 9 or 777 (ADR 0054), its text
/// stripped of control characters and capped.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalNotification {
    /// `None` when the program gave none (OSC 9 never does).
    pub title: Option<String>,
    pub body: String,
}

impl TerminalNoticeBatch {
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.bells == 0
            && self.clipboard.is_none()
            && self.progress.is_none()
            && self.notifications.is_empty()
            && self.finished_commands.is_empty()
            && self.command_running.is_none()
    }
}

impl TerminalNoticeProbe {
    pub fn take(&self) -> TerminalNoticeBatch {
        let Ok(mut notices) = lock_pane(&self.notices) else {
            return TerminalNoticeBatch::default();
        };
        TerminalNoticeBatch {
            title: std::mem::take(&mut notices.title_changed).then(|| notices.title.clone()),
            bells: std::mem::take(&mut notices.bells),
            clipboard: std::mem::take(&mut notices.clipboard),
            progress: notices.take_progress(),
            notifications: std::mem::take(&mut notices.notifications),
            finished_commands: std::mem::take(&mut notices.finished_commands),
            command_running: std::mem::take(&mut notices.command_changed)
                .then(|| notices.command.is_some()),
        }
    }

    /// How long until a progress the program stopped updating times out, while one shows,
    /// so the monitor takes the notices then (ADR 0054).
    pub fn progress_timeout(&self) -> Option<Duration> {
        lock_pane(&self.notices).ok()?.progress_timeout()
    }
}

/// Tracks which agent occupies one Terminal: the process probe names it, and its state is
/// `Unknown` until its hooks report (ADR 0014). Poll it every
/// [`TerminalAgentProbe::poll_interval`].
pub struct TerminalAgentProbe {
    #[cfg(unix)]
    pub(super) master: Weak<Mutex<Box<dyn MasterPty + Send>>>,
    pub(super) process: ProcessProbe,
    pub(super) notices: SharedTerminalNotices,
    pub(super) revision: Arc<AtomicU64>,
    /// The terminal revision the last tick saw; new output keeps process probing fast.
    pub(super) activity_revision: Option<u64>,
    #[cfg(unix)]
    pub(super) last_foreground_group: Option<UnixPid>,
    #[cfg(windows)]
    pub(super) commands_ended: u64,
}

impl TerminalAgentProbe {
    pub fn poll_interval(&self) -> Duration {
        lock_pane(&self.notices)
            .map_or(AGENT_POLL_INTERVAL, |notices| notices.agent.poll_interval())
    }

    pub fn agent(&self) -> Option<AgentKind> {
        lock_pane(&self.notices).ok()?.agent.agent()
    }

    pub fn resume(&self) -> Option<Option<crate::AgentResume>> {
        lock_pane(&self.notices).ok()?.agent.resume()
    }

    /// One tick. `Some(None)` means the agent left; `Some(Some(_))` is the agent and state
    /// to publish. Hook events queued since the last tick are applied after the process
    /// table has named the agent; events arriving before that force the probe.
    pub fn poll(&mut self) -> Option<Option<AgentSnapshot>> {
        let now = Instant::now();
        let foreground_changed = self.foreground_changed();
        let revision = self.revision.load(Ordering::Acquire);
        let output_changed = self.activity_revision != Some(revision);
        self.activity_revision = Some(revision);
        let (probe, event_count) = {
            let mut notices = lock_pane(&self.notices).ok()?;
            if notices.agent_stopping {
                return None;
            }
            let unnamed_reporter = notices.agent.agent().is_none()
                && notices.agent_events.iter().any(AgentNotice::names_agent);
            let force = foreground_changed || unnamed_reporter;
            (
                notices
                    .agent
                    .wants_process_probe(now, force, output_changed)
                    .then_some(unnamed_reporter),
                notices.agent_events.len(),
            )
        };
        // OS work never holds the notice lock, so shutdown can freeze immediately.
        let process = probe.map(|unnamed_reporter| {
            // A hook from a process the table does not show yet means the shared snapshot
            // is stale: read it again, or `ShellOnly` would have the event dropped and the
            // agent's first report lost.
            if unnamed_reporter {
                process_snapshot().refreshed_at = None;
            }
            self.probe_process()
        });
        let mut notices = lock_pane(&self.notices).ok()?;
        if notices.agent_stopping {
            return None;
        }
        let mut publish = AgentPublish::Nothing;
        if let Some(process) = process.filter(|p| *p != ProcessProbeResult::ShellOnly) {
            publish = notices.agent.observe_process(process, now);
        }
        // Hooks arriving during the OS probe belong to the next observation: the
        // foreground job may have changed after we sampled it.
        let count = event_count.min(notices.agent_events.len());
        let events = notices.agent_events.drain(..count).collect::<Vec<_>>();
        for event in events {
            match event.apply(&mut notices.agent) {
                AgentPublish::Nothing => {}
                next => publish = next,
            }
        }
        // A command an Agent ran in says nothing when it ends (ADR 0055): the Agent's own
        // states already did.
        if notices.agent.agent().is_some()
            && let Some(command) = notices.command.as_mut()
        {
            command.agent = true;
        }
        // An exit-tail hook belongs to the job that just left, not to the bare shell.
        if process == Some(ProcessProbeResult::ShellOnly) {
            // The program that reported its progress over OSC 7501 is gone (ADR 0054).
            notices.end_status_progress();
            match notices
                .agent
                .observe_process(ProcessProbeResult::ShellOnly, now)
            {
                AgentPublish::Nothing => {}
                next => publish = next,
            }
        }
        match publish {
            AgentPublish::Nothing => None,
            AgentPublish::Snapshot(snapshot) => Some(Some(snapshot)),
            AgentPublish::Cleared => Some(None),
        }
    }

    /// A foreground group change forces an early process probe. Windows has no such group:
    /// there the shell says when a command of its own has ended.
    fn foreground_changed(&mut self) -> bool {
        #[cfg(unix)]
        {
            let Some(master) = self.master.upgrade() else {
                return false;
            };
            let group = self.process.foreground_group(&master);
            let changed =
                self.last_foreground_group.is_some() && group != self.last_foreground_group;
            self.last_foreground_group = group;
            changed
        }
        #[cfg(windows)]
        {
            let ended = lock_pane(&self.notices)
                .map_or(self.commands_ended, |notices| notices.commands_ended);
            std::mem::replace(&mut self.commands_ended, ended) != ended
        }
    }

    fn probe_process(&self) -> ProcessProbeResult {
        #[cfg(unix)]
        {
            match self.master.upgrade() {
                Some(master) => self.process.probe_agent(&master),
                None => ProcessProbeResult::Unidentified,
            }
        }
        #[cfg(windows)]
        {
            self.process.probe_agent()
        }
    }
}
