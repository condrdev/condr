use super::*;
use crate::agent::program_status::{BlockedKind, ProgramState};
use condr_ghostty_vt::{
    BlockedKind as VtBlockedKind, Event, ProgramState as VtProgramState,
    ProgressState as VtProgressState,
};

/// Out-of-band signals the VT emits alongside grid changes: the OSC 0/2 title, BEL, OSC
/// 52 copies, the program's progress and desktop notifications (ADR 0054), and the shell
/// commands it marked (ADR 0055); the Agent probe takes the Agent's own reports. The
/// monitor drains the rest with [`TerminalNoticeProbe::take`]; bells are counted, not
/// queued, and only the latest clipboard payload is retained.
#[derive(Debug, Default)]
pub(super) struct TerminalNotices {
    pub(super) title: Option<String>,
    pub(super) title_changed: bool,
    pub(super) bells: u64,
    pub(super) clipboard: Option<String>,
    pub(super) progress: Option<TerminalProgress>,
    pub(super) progress_changed: bool,
    /// The progress came from the program's own OSC 7501 report, not OSC 9;4, so the
    /// report that moves on ends it (ADR 0054).
    pub(super) progress_from_status: bool,
    /// When the program last reported its progress, for [`PROGRESS_TIMEOUT`].
    pub(super) progress_at: Option<Instant>,
    /// OSC 9 and 777 notifications the program sent, oldest first (ADR 0054).
    pub(super) notifications: Vec<TerminalNotification>,
    /// The shell command running now, as its shell marked it (ADR 0055).
    pub(super) command: Option<RunningCommand>,
    /// A command started or ended since the monitor last took the notices (ADR 0088).
    pub(super) command_changed: bool,
    pub(super) finished_commands: Vec<FinishedCommand>,
    /// How many commands have ended, however short, and how the last one did, which a
    /// declared setup waits on (ADR 0084).
    pub(super) commands_ended: u64,
    pub(super) last_exit: Option<i32>,
    /// What the agent said since the agent probe last drained them, oldest first.
    pub(super) agent_events: Vec<AgentNotice>,
    pub(super) agent: AgentDetector,
    pub(super) agent_stopping: bool,
    /// The shell's integration said, before the person's startup files, that it marks its
    /// prompts (ADR 0059). Never cleared.
    pub(super) shell_announced: bool,
    /// When the shell first marked a prompt (OSC 133;A), and when it first reported its
    /// directory, which a Windows PowerShell does at each prompt (ADR 0059). Never cleared.
    pub(super) first_prompt: Option<Instant>,
    pub(super) first_cwd_report: Option<Instant>,
}

pub(super) type SharedTerminalNotices = Arc<Mutex<TerminalNotices>>;

/// One thing the PTY reader scanned out for the agent detector, applied on the probe's
/// tick so it is ordered against the process table like a hook event.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum AgentNotice {
    Hook(AgentEvent),
    Status(ProgramStatus),
    PromptStart,
    Reset,
}

impl AgentNotice {
    /// Whether the notice names a known agent, so one arriving while the process table
    /// shows none is worth a fresh look at the table: a hook always does, a report only
    /// through its `app`, and a `brew` that learned the protocol never.
    pub(super) fn names_agent(&self) -> bool {
        match self {
            Self::Hook(_) => true,
            Self::Status(status) => status
                .app
                .as_deref()
                .is_some_and(|app| AgentKind::parse_label(app).is_some()),
            Self::PromptStart | Self::Reset => false,
        }
    }

    pub(super) fn apply(&self, agent: &mut AgentDetector) -> AgentPublish {
        match self {
            Self::Hook(event) => agent.observe_event(event),
            Self::Status(status) => agent.observe_status(status),
            Self::PromptStart => agent.observe_prompt_start(),
            Self::Reset => agent.observe_reset(),
        }
    }
}

/// The title of the OSC 777 notification Condr's shell integration announces itself
/// with, `condr://shell;integration` (ADR 0059).
const SHELL_INTEGRATION_TITLE: &str = "condr://shell";

/// How long a progress lasts without a new report, as in Ghostty (ADR 0054).
pub(super) const PROGRESS_TIMEOUT: Duration = Duration::from_secs(15);

/// How long a shell command runs before its end is worth a notification (ADR 0055).
pub const LONG_COMMAND: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug)]
pub(super) struct RunningCommand {
    pub(super) started: Instant,
    /// Whether an Agent was seen in the Pane while it ran.
    pub(super) agent: bool,
}

/// A notification's text beyond this is cut; an OS shows a few lines of it anyway.
const MAX_NOTIFICATION_BODY_CHARS: usize = 1024;
/// Notifications a program sends faster than the monitor drains them; the oldest go.
const MAX_QUEUED_NOTIFICATIONS: usize = 8;

/// More queued notices than this means nobody is draining them; the oldest go.
const MAX_QUEUED_AGENT_EVENTS: usize = 64;

impl TerminalNotices {
    pub(super) fn record_agent_event(&mut self, event: AgentNotice) {
        if self.agent_events.len() == MAX_QUEUED_AGENT_EVENTS {
            self.agent_events.remove(0);
        }
        self.agent_events.push(event);
    }

    fn record_title(&mut self, title: Option<String>) {
        if self.title != title {
            self.title = title;
            self.title_changed = true;
        }
    }

    fn record_progress(&mut self, progress: Option<TerminalProgress>) {
        self.progress_at = progress.is_some().then(Instant::now);
        if self.progress != progress {
            self.progress = progress;
            self.progress_changed = true;
        }
    }

    fn record_osc_progress(&mut self, progress: Option<TerminalProgress>) {
        self.progress_from_status = false;
        self.record_progress(progress);
    }

    /// A program's root OSC 7501 record with a percentage shows as its progress: working
    /// as progress, blocked as paused. A root report without one ends a progress an
    /// earlier report gave, and leaves an OSC 9;4 progress alone (ADR 0054).
    fn record_status_progress(&mut self, status: &condr_ghostty_vt::ProgramStatus) {
        let state = match status.state {
            VtProgramState::Working => TerminalProgressState::Normal,
            VtProgramState::Blocked => TerminalProgressState::Paused,
            _ => return self.end_status_progress(),
        };
        let Some(percent) = status.progress else {
            return self.end_status_progress();
        };
        self.progress_from_status = true;
        self.record_progress(Some(TerminalProgress {
            state,
            percent: Some(percent),
        }));
    }

    pub(super) fn end_status_progress(&mut self) {
        if std::mem::take(&mut self.progress_from_status) {
            self.record_progress(None);
        }
    }

    /// The progress the program reported, or `None` once an OSC 9;4 progress went
    /// [`PROGRESS_TIMEOUT`] without a report: a program that died mid-task does not keep
    /// its bar. An OSC 7501 record is a state the program holds without repeating it, so
    /// its progress lasts until a report, a prompt or the program's exit ends it.
    pub(super) fn take_progress(&mut self) -> Option<Option<TerminalProgress>> {
        if self.progress_timeout().is_some_and(|left| left.is_zero()) {
            self.record_progress(None);
        }
        std::mem::take(&mut self.progress_changed).then_some(self.progress)
    }

    /// How long an OSC 9;4 progress has left before it times out, while one shows.
    pub(super) fn progress_timeout(&self) -> Option<Duration> {
        let reported = self.progress_at.filter(|_| !self.progress_from_status)?;
        Some(PROGRESS_TIMEOUT.saturating_sub(reported.elapsed()))
    }

    fn record_notification(&mut self, title: &str, body: &str) {
        let body = body
            .chars()
            .filter(|character| !character.is_control())
            .collect::<String>();
        let body = body
            .trim()
            .chars()
            .take(MAX_NOTIFICATION_BODY_CHARS)
            .collect::<String>();
        let title = sanitize_terminal_title(title);
        if body.is_empty() && title.is_none() {
            return;
        }
        if self.notifications.len() == MAX_QUEUED_NOTIFICATIONS {
            self.notifications.remove(0);
        }
        self.notifications
            .push(TerminalNotification { title, body });
    }

    fn record_command_start(&mut self) {
        self.command_changed |= self.command.is_none();
        self.command = Some(RunningCommand {
            started: Instant::now(),
            agent: self.agent.agent().is_some(),
        });
    }

    fn record_command_end(&mut self, exit_code: Option<i32>) {
        let Some(command) = self.command.take() else {
            return;
        };
        self.command_changed = true;
        self.commands_ended += 1;
        self.last_exit = exit_code;
        let duration = command.started.elapsed();
        if command.agent || self.agent.agent().is_some() || duration < LONG_COMMAND {
            return;
        }
        if self.finished_commands.len() == MAX_QUEUED_NOTIFICATIONS {
            self.finished_commands.remove(0);
        }
        self.finished_commands.push(FinishedCommand {
            exit_code,
            duration,
        });
    }

    fn record_clipboard(&mut self, text: String) {
        if text.len() <= MAX_PENDING_CLIPBOARD_BYTES {
            self.clipboard = Some(text);
        }
    }
}

/// Drops control characters, trims, and caps the length. Empty becomes `None`. Spinner
/// glyphs stay: Claude Code ("✳ Claude Code") and Codex ("⠼ condr") animate them as
/// their activity indicator, and Windows Terminal shows them as is.
pub(super) fn sanitize_terminal_title(raw: &str) -> Option<String> {
    let title = raw
        .chars()
        .filter(|character| !character.is_control())
        .collect::<String>();
    let title = title
        .trim()
        .chars()
        .take(MAX_TERMINAL_TITLE_CHARS)
        .collect::<String>();
    (!title.is_empty()).then_some(title)
}

/// Whether `title` is the console's default, which ConPTY reports for a program that set
/// none of its own, PowerShell among them: its executable's full path, after a prefix
/// such as "Administrator: " when elevated. A Pane showing it is a Pane with no title.
pub(super) fn is_console_default_title(title: &str) -> bool {
    let path = title.rsplit_once(": ").map_or(title, |(_, path)| path);
    let bytes = path.as_bytes();
    bytes.len() > 7
        && bytes[0].is_ascii_alphabetic()
        && bytes[1..3] == *b":\\"
        && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".exe")
}

/// Applies what the VT reported while it parsed one chunk and returns its answers for the
/// PTY, in stream order. Runs on the PTY reader, after the terminal's lock is released.
pub(super) fn apply_terminal_events(
    events: Vec<Event>,
    notices: &SharedTerminalNotices,
    reported_cwd: &Mutex<ReportedCwd>,
) -> Vec<u8> {
    let mut replies = Vec::new();
    if events.is_empty() {
        return replies;
    }
    let mut notices = notices.lock().expect("terminal notices lock poisoned");
    let mut events = events.into_iter().peekable();
    while let Some(event) = events.next() {
        match event {
            // RIS reports a clear of every record just ahead of the reset itself; that is
            // the reset, not a program speaking OSC 7501, and must not mark a plain shell
            // as one that does.
            Event::ProgramStatus(status)
                if status.state == VtProgramState::Clear
                    && status.id.is_empty()
                    && matches!(events.peek(), Some(Event::Reset)) => {}
            Event::WritePty(bytes) => replies.extend(bytes),
            Event::Bell => notices.bells = notices.bells.saturating_add(1),
            Event::TitleChanged(title) => notices.record_title(
                sanitize_terminal_title(&title).filter(|title| !is_console_default_title(title)),
            ),
            Event::PwdChanged(pwd) => {
                notices.first_cwd_report.get_or_insert_with(Instant::now);
                if let Some(cwd) = reported_cwd_of(&pwd) {
                    record_reported_cwd(reported_cwd, cwd);
                }
            }
            Event::ClipboardWrite(text) => notices.record_clipboard(text),
            // Condr's own Agent events and its shell integration's announcement travel as
            // OSC 777 notifications too.
            Event::Notification { title, body } => {
                let payload = format!("{AGENT_EVENT_OSC_PREFIX}{body}");
                if title == SHELL_INTEGRATION_TITLE {
                    notices.shell_announced |= body == "integration";
                } else if format!("777;notify;{title};") == AGENT_EVENT_OSC_PREFIX {
                    if let Some(event) = AgentEvent::decode(payload.as_bytes()) {
                        notices.record_agent_event(AgentNotice::Hook(event));
                    }
                } else {
                    notices.record_notification(&title, &body);
                }
            }
            Event::ProgramStatus(status) => {
                if status.id.is_empty() {
                    notices.record_status_progress(&status);
                }
                notices.record_agent_event(AgentNotice::Status(program_status(status)));
            }
            // A prompt or a reset only matters to records the protocol keeps; a plain
            // shell's prompt marks must not wake the process probe.
            Event::PromptStart => {
                notices.first_prompt.get_or_insert_with(Instant::now);
                if notices.agent.reports_program_status() {
                    notices.record_agent_event(AgentNotice::PromptStart);
                }
                // A prompt ends the program's records, its progress among them.
                notices.end_status_progress();
            }
            Event::CommandStart => notices.record_command_start(),
            Event::CommandEnd(exit_code) => notices.record_command_end(exit_code),
            Event::Progress(progress) => {
                notices.record_osc_progress(progress.map(|progress| TerminalProgress {
                    state: match progress.state {
                        VtProgressState::Normal => TerminalProgressState::Normal,
                        VtProgressState::Error => TerminalProgressState::Error,
                        VtProgressState::Indeterminate => TerminalProgressState::Indeterminate,
                        VtProgressState::Paused => TerminalProgressState::Paused,
                    },
                    percent: progress.percent,
                }))
            }
            Event::Reset => {
                // RIS clears the title and progress without reports of their own.
                notices.record_title(None);
                notices.record_progress(None);
                notices.progress_from_status = false;
                notices.command_changed |= notices.command.take().is_some();
                if notices.agent.reports_program_status() {
                    notices.record_agent_event(AgentNotice::Reset);
                }
            }
            Event::RenderHold(_) => {}
        }
    }
    replies
}

fn program_status(status: condr_ghostty_vt::ProgramStatus) -> ProgramStatus {
    let present = |text: String| (!text.is_empty()).then_some(text);
    ProgramStatus {
        state: match status.state {
            VtProgramState::Idle => ProgramState::Idle,
            VtProgramState::Working => ProgramState::Working,
            VtProgramState::Done => ProgramState::Done,
            VtProgramState::Blocked => ProgramState::Blocked,
            VtProgramState::Error => ProgramState::Error,
            VtProgramState::Clear => ProgramState::Clear,
        },
        id: present(status.id),
        kind: status.kind.map(|kind| match kind {
            VtBlockedKind::Permission => BlockedKind::Permission,
            VtBlockedKind::Question => BlockedKind::Question,
            VtBlockedKind::Auth => BlockedKind::Auth,
        }),
        app: present(status.app),
        msg: present(status.message),
    }
}

/// Writes the VT's answers to the program, ahead of queued user input.
pub(super) fn write_terminal_replies(input: &TerminalInput, replies: Vec<u8>) -> io::Result<()> {
    if replies.is_empty() {
        return Ok(());
    }
    input.write_terminal_reply(replies)
}
