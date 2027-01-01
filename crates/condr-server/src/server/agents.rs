use std::collections::HashMap;

use condr_core::agent_hooks::HooksReport;
use condr_core::agent_skill::SkillReport;
use condr_core::chat::{MessageId, MessagePart, Origin, Sender};
use condr_core::protocol::{
    AgentCall, AgentHooks, AgentInfo, AgentPrompt, AgentSkill, AgentStart, AgentWait, Caller,
    ChatSend, Failure, MAX_AGENT_WAIT_MS, Respond, kind,
};
use condr_core::{AgentKind, AgentState};

use super::pane_input::{End, InputKind, PendingInput, Step, Then};
use super::*;

/// What stands for a terminal's instance in a Chat, which has none; theirs begin at 1.
const CHAT_INSTANCE: u64 = 0;

#[derive(Default)]
pub(super) struct AgentControl {
    resumes: HashMap<PaneId, RestoringAgent>,
    names: HashMap<PaneId, ManagedAgent>,
    live: HashMap<PaneId, AgentKind>,
    generations: HashMap<PaneId, u64>,
    /// Each connection's one wait, by its client id, and the Call it answers.
    waiters: HashMap<u64, (AgentWaiter, Respond<AgentInfo>)>,
}

/// A recovered Pane's Agent resume, from its queueing until its Agent appears.
struct RestoringAgent {
    deadline: Instant,
    submitted: bool,
}

struct ManagedAgent {
    name: String,
    kind: AgentKind,
    instance: u64,
    deadline: Option<Instant>,
    pending: bool,
    observed: bool,
}

pub(super) struct AgentWaiter {
    pane_id: PaneId,
    instance: u64,
    generation: u64,
    kind: AgentKind,
    until: Vec<AgentState>,
    needs_change: bool,
    starting: bool,
    deadline: Instant,
}

/// What a request that answers with its Agent comes to.
enum Settled {
    Ready(AgentInfo),
    /// A wait, answered once the Agent reaches its state.
    Waiting(AgentWaiter),
}

/// An Agent request refused while the Server stops, in the words a 0.3.3 Client also heard
/// for one naming another Server or Session.
fn refused() -> Failure {
    Failure::new(
        kind::INVALID_AGENT_REQUEST,
        "unknown Server/Session or Server is stopping",
    )
}

/// Accepts a Hooks operation before touching configuration or invoking an agent CLI.
/// Once accepted, shutdown waits for its real result; disk I/O holds no Session lock. It
/// answers on the loop: a 0.3.3 Client's `AgentResult` has no request id, so it pairs
/// Hooks' and Available's answers by the order it asked, compat(0.3.3).
fn hooks(requester: &Requester, request: AgentHooks, respond: Respond<HooksReport>) -> bool {
    let Some(_operation) = requester.lifecycle.begin_operation() else {
        return respond.fail(refused());
    };
    let result = condr_core::agent_hooks::HookTarget::local()
        .ok_or_else(|| Failure::new(kind::NO_HOME_DIRECTORY, "cannot locate the home directory"))
        .and_then(|target| {
            condr_core::agent_hooks::run(&target, request.agent, request.action).map_err(|err| {
                Failure::new(
                    match err.kind() {
                        io::ErrorKind::InvalidData => kind::HOOKS_CONFIG_INVALID,
                        _ => kind::IO,
                    },
                    err.to_string(),
                )
            })
        });
    respond.answer(result)
}

/// Installs, removes or reports the Condr Skill on this machine (ADR 0105), for the Agents
/// on the Server's PATH; off the loop, since no 0.3.3 Client pairs its answer. Shutdown
/// waits for it, as for any write.
fn skill(requester: &Requester, request: AgentSkill, respond: Respond<SkillReport>) -> bool {
    requester.off_loop_call(Shutdown::Waits, respond, move || {
        let target = condr_core::agent_hooks::HookTarget::local().ok_or_else(|| {
            Failure::new(kind::NO_HOME_DIRECTORY, "cannot locate the home directory")
        })?;
        condr_core::agent_skill::run(&target, &agents_on_path(), request.action)
            .map_err(|error| Failure::new(kind::IO, error.to_string()))
    })
}

/// The Agents on the Server's PATH, whose own skills folders the Skill is due in.
fn agents_on_path() -> Vec<AgentKind> {
    condr_core::agent_discovery::discover()
        .into_iter()
        .map(|installation| installation.kind)
        .collect()
}

/// At Server start, brings every copy of the Skill due to this `condr`'s text while any
/// exists (ADR 0105), on its own thread so startup never waits on the disk.
pub fn refresh_skill() {
    thread::spawn(|| {
        let Some(target) = condr_core::agent_hooks::HookTarget::local() else {
            tracing::warn!("the Condr Skill was not refreshed: no home directory");
            return;
        };
        match condr_core::agent_skill::refresh(&target, &agents_on_path()) {
            Ok(true) => tracing::info!("the Condr Skill was brought up to date"),
            Ok(false) => {}
            Err(error) => tracing::warn!("the Condr Skill was not refreshed: {error}"),
        }
    });
}

/// A recovered Pane's Agent resume, typed once its shell is at the prompt (ADR 0005). It
/// looks at the shell only every `RESUME_RETRY_INTERVAL`.
struct ResumeInput {
    resume: condr_core::AgentResume,
    /// What was changed in the Chat it was, as arguments (ADR 0115).
    settings: Vec<String>,
    /// What says whether something of the CLI's still has the conversation.
    protocol: Option<&'static dyn chats::Protocol>,
    deadline: Instant,
    next_check: Instant,
}

impl PendingInput for ResumeInput {
    fn kind(&self) -> InputKind {
        InputKind::Resume
    }

    fn deadline(&self) -> Instant {
        self.deadline
    }

    fn step(&mut self, probe: &condr_core::TerminalLaunchProbe, _typed: bool) -> Step {
        let now = Instant::now();
        if now >= self.deadline {
            return Step::Expired;
        }
        if now < self.next_check {
            return Step::Wait;
        }
        self.next_check = now + RESUME_RETRY_INTERVAL;
        if !probe.is_ready() {
            return Step::Wait;
        }
        // Session validation bounds the ID to a plain token; the shell resolves the CLI.
        // Codex's shared server may, which only a `codex` started as a person would joins.
        let id = &self.resume.session_id;
        if self
            .protocol
            .is_some_and(|protocol| protocol.still_held(id))
        {
            return Step::Type(as_typed(&self.resume));
        }
        if self.settings.is_empty() {
            return Step::Type(self.resume.command());
        }
        // A setting is any text, which the probe quotes for the shell.
        let args = [self.resume.args(), self.settings.clone()].concat();
        let mut installations = condr_core::agent_discovery::discover().into_iter();
        let installation = installations.find(|found| found.kind == self.resume.kind);
        match installation.map(|installation| probe.command(&installation, &args)) {
            Some(Ok(line)) => Step::Type(line),
            Some(Err(error)) if error.kind() == io::ErrorKind::WouldBlock => Step::Wait,
            Some(Err(error)) => Step::Fail(error.to_string()),
            None => Step::Fail("it is not installed".into()),
        }
    }

    /// Only while the Pane still holds the reservation and no Agent runs there.
    fn typing(&mut self, state: &RuntimeState, pane_id: PaneId) -> bool {
        if !state.resume_reserved(pane_id) {
            return false;
        }
        let (_, terminal) = state.terminals.running(pane_id).expect("current");
        terminal.restore_agent(self.resume.clone());
        true
    }

    fn finish(
        self: Box<Self>,
        state: &mut RuntimeState,
        pane_id: PaneId,
        end: End,
    ) -> Option<Then> {
        let reason = match end {
            End::Typed => {
                if let Some(restoring) = state.agent_control.resumes.get_mut(&pane_id) {
                    restoring.submitted = true;
                }
                return None;
            }
            End::Refused => return None,
            End::Failed(reason) => reason,
            End::Expired => "agent resume timed out".into(),
        };
        if state.resume_reserved(pane_id) {
            state.report_resume_failure(pane_id, &reason);
            state.agent_control.resumes.remove(&pane_id);
        }
        None
    }
}

/// A resume as a person would type it.
fn as_typed(resume: &condr_core::AgentResume) -> String {
    let args = resume.args().join(" ");
    format!("{} {args}", resume.kind.spec().executable)
}

/// After a resume was typed, from the Pane's probe: one whose Agent has not appeared by
/// its deadline is reported. A terminal may have another later, as when a handover to it is
/// tried again (ADR 0115).
pub(super) fn watch_resume(state: &Arc<Mutex<RuntimeState>>, pane_id: PaneId, instance_id: u64) {
    let mut state = state.lock().or_abort();
    if !state.terminal_is_current(pane_id, instance_id) || !state.resume_reserved(pane_id) {
        return;
    }
    let restoring = &state.agent_control.resumes[&pane_id];
    if restoring.submitted && Instant::now() >= restoring.deadline {
        state.report_resume_failure(pane_id, "agent resume timed out");
        state.agent_control.resumes.remove(&pane_id);
    }
}

impl RuntimeState {
    pub(super) fn queue_agent_resumes(&mut self) {
        for pane_id in self
            .terminals
            .iter()
            .map(|(pane_id, _)| pane_id)
            .collect::<Vec<_>>()
        {
            self.queue_agent_resume(pane_id);
        }
    }

    /// Goes on with the conversation the Session has for the Pane, once its shell is ready.
    pub(super) fn queue_agent_resume(&mut self, pane_id: PaneId) {
        let Some(resume) = self
            .session
            .pane(pane_id)
            .and_then(|pane| pane.agent_resume())
        else {
            return;
        };
        self.queue_resume(pane_id, resume.clone(), Vec::new());
    }

    pub(super) fn queue_resume(
        &mut self,
        pane_id: PaneId,
        resume: condr_core::AgentResume,
        settings: Vec<String>,
    ) {
        let protocol = self.chats.protocol(resume.kind);
        let deadline = Instant::now() + Duration::from_secs(30);
        self.agent_control.resumes.insert(
            pane_id,
            RestoringAgent {
                deadline,
                submitted: false,
            },
        );
        self.terminals.queue_input(
            pane_id,
            Box::new(ResumeInput {
                resume,
                settings,
                protocol,
                deadline,
                next_check: Instant::now(),
            }),
        );
    }

    /// As after a resume was typed whose Agent never came.
    #[cfg(all(test, unix))]
    pub(super) fn resumed_in_vain(&mut self, pane_id: PaneId) {
        let restoring = RestoringAgent {
            deadline: Instant::now(),
            submitted: true,
        };
        self.agent_control.resumes.insert(pane_id, restoring);
    }

    /// Whether `pane_id` holds a resume reservation with no Agent running there yet.
    pub(super) fn resume_reserved(&self, pane_id: PaneId) -> bool {
        !self.agent_control.live.contains_key(&pane_id)
            && self.agent_control.resumes.contains_key(&pane_id)
    }

    fn report_resume_failure(&self, pane_id: PaneId, reason: &str) {
        let Some(resume) = self
            .session
            .pane(pane_id)
            .and_then(|pane| pane.agent_resume())
        else {
            return;
        };
        let message = format!(
            "Could not resume {}: {reason}. Retry with: {}",
            resume.kind.label(),
            as_typed(resume),
        );
        tracing::info!("Pane {}: {message}", pane_id.as_u64());
        if let Some(terminal) = self.terminals.get(pane_id) {
            terminal.print_notice(&message);
        }
    }

    pub(super) fn record_agent_resume(
        &mut self,
        pane_id: PaneId,
        resume: Option<condr_core::AgentResume>,
    ) {
        // A final hook drain cannot revive a Terminal whose EOF was already handled.
        let resume =
            resume.filter(|_| self.terminals.phase(pane_id) != Some(TerminalPhase::Exited));
        let previous = self
            .session
            .pane(pane_id)
            .and_then(|pane| pane.agent_resume())
            .cloned();
        if self.session.set_pane_agent_resume(pane_id, resume.clone()) {
            self.conversation_changed(pane_id, resume.as_ref());
            let snapshot = self.session.snapshot();
            match validate_persistable_snapshot(&snapshot) {
                Ok(()) => self.schedule_snapshot(snapshot),
                Err(error) => {
                    self.session.set_pane_agent_resume(pane_id, previous);
                    tracing::warn!(
                        "cannot persist agent resume for Pane {}: {error}",
                        pane_id.as_u64()
                    );
                }
            }
        }
    }

    /// Answers a request that answers with its Agent: now, or, for a wait, once the Agent
    /// reaches its state. Says whether the connection must close.
    fn settle(
        &mut self,
        client_id: u64,
        settled: Result<Settled, Failure>,
        respond: Respond<AgentInfo>,
    ) -> bool {
        match settled {
            Ok(Settled::Ready(info)) => respond.ok(info),
            Ok(Settled::Waiting(wait)) => {
                self.agent_control
                    .waiters
                    .insert(client_id, (wait, respond));
                self.complete_agent_waits();
                false
            }
            Err(failure) => respond.fail(failure),
        }
    }

    fn list_agents(&self) -> Vec<AgentInfo> {
        let mut panes = self
            .agent_control
            .live
            .keys()
            .chain(self.agent_control.names.keys())
            .copied()
            .collect::<Vec<_>>();
        panes.sort_by_key(|pane| pane.as_u64());
        panes.dedup();
        panes
            .into_iter()
            .filter_map(|pane| self.agent_info(pane))
            .collect()
    }

    /// Whether a new Agent may be called `name`.
    pub(super) fn agent_name_free(&mut self, name: &str) -> Result<(), Failure> {
        check_name(name)?;
        self.expire_agent_operations(Instant::now());
        let mut names = self.agent_control.names.values();
        if names.any(|agent| agent.name == name) {
            return Err(Failure::new(
                kind::AGENT_NAME_IN_USE,
                format!("agent name {name} is already in use"),
            ));
        }
        Ok(())
    }

    /// Whether the Pane has an Agent, or one about to start.
    pub(super) fn agent_holds(&self, pane_id: PaneId) -> bool {
        self.agent_control.names.contains_key(&pane_id)
            || self.agent_control.live.contains_key(&pane_id)
            || self.agent_control.resumes.contains_key(&pane_id)
    }

    /// The Agent of the Chat in `pane_id`, which has its row whether its process runs or not
    /// (ADR 0115). A name stays when only the kind changes.
    pub(super) fn agent_in_chat(&mut self, pane_id: PaneId, kind: AgentKind, name: Option<String>) {
        self.agent_control.live.insert(pane_id, kind);
        if let Some(name) = name {
            self.agent_control.names.insert(
                pane_id,
                ManagedAgent {
                    name,
                    kind,
                    instance: CHAT_INSTANCE,
                    deadline: None,
                    pending: false,
                    observed: true,
                },
            );
        } else if let Some(managed) = self.agent_control.names.get_mut(&pane_id) {
            managed.kind = kind;
        }
    }

    pub(super) fn agent_lives(&self, pane_id: PaneId) -> bool {
        self.agent_control.live.contains_key(&pane_id)
    }

    pub(super) fn agent_name(&self, pane_id: PaneId) -> Option<String> {
        let managed = self.agent_control.names.get(&pane_id)?;
        Some(managed.name.clone())
    }

    /// The Agent goes on in the Pane's new terminal, where it has yet to appear, under the
    /// `name` it had (ADR 0115).
    pub(super) fn agent_goes_on(&mut self, pane_id: PaneId, kind: AgentKind, name: Option<String>) {
        if let (Some(name), Some((instance, _))) = (name, self.terminals.running(pane_id)) {
            let managed = ManagedAgent {
                name,
                kind,
                instance,
                // Until the handover is over, which has limits of its own.
                deadline: None,
                pending: true,
                observed: false,
            };
            self.agent_control.names.insert(pane_id, managed);
        }
    }

    /// Whoever waits for the Pane's Agent waits for it on its new side.
    pub(super) fn handed_over(&mut self, pane_id: PaneId) {
        let Ok(instance) = self.agent_terminal_instance(pane_id) else {
            return;
        };
        let generation = self.agent_control.generations.get(&pane_id);
        let generation = generation.copied().unwrap_or_default();
        for (wait, _) in self.agent_control.waiters.values_mut() {
            if wait.pane_id == pane_id {
                (wait.instance, wait.generation) = (instance, generation);
            }
        }
    }

    /// The Pane's handover came to its end: its Agent is there, or has let go of its name.
    pub(super) fn handover_ended(&mut self, pane_id: PaneId) {
        let lives = self.agent_lives(pane_id);
        if let Some(managed) = self.agent_control.names.get_mut(&pane_id)
            && managed.pending
            && managed.deadline.is_none()
        {
            managed.pending = false;
            if !lives {
                self.agent_control.names.remove(&pane_id);
            }
        }
        self.agent_changed(pane_id, false);
    }

    fn start_agent(
        &mut self,
        request: AgentStart,
        launch: Option<(u64, io::Result<String>)>,
    ) -> Result<Settled, Failure> {
        let AgentStart {
            name,
            kind: agent,
            pane_id,
            args,
            timeout_ms,
            // Among `args` by now.
            conversation: _,
            here: _,
        } = request;
        check_name(&name)?;
        let deadline = deadline(timeout_ms)?;
        if timeout_ms <= 3_000 {
            return Err(Failure::new(
                kind::INVALID_AGENT_TIMEOUT,
                "start timeout must exceed the 3000 ms detection grace",
            ));
        }
        if args.iter().map(String::len).sum::<usize>() > 128 * 1024
            || args.iter().any(|arg| arg.chars().any(char::is_control))
        {
            return Err(Failure::new(
                kind::INVALID_AGENT_ARGS,
                "agent arguments exceed 128 KiB or contain control characters",
            ));
        }
        self.agent_name_free(&name)?;
        self.setup_allows_agent(pane_id)?;
        let instance = self.agent_terminal_instance(pane_id)?;
        if self.agent_holds(pane_id) {
            return Err(Failure::new(
                kind::PANE_BUSY,
                "Pane already contains an agent or a pending launch",
            ));
        }
        let (launch_instance, prepared) = launch.ok_or_else(|| {
            Failure::new(
                kind::AGENT_UNAVAILABLE,
                format!(
                    "{} is not executable on the Server's PATH",
                    agent.spec().executable
                ),
            )
        })?;
        if launch_instance != instance {
            return Err(Failure::new(
                kind::PANE_NOT_RUNNING,
                "Terminal changed during launch preparation",
            ));
        }
        prepared
            .and_then(|command| {
                self.terminals
                    .get(pane_id)
                    .expect("its launch instance")
                    .submit(&command)
            })
            .map_err(|err| {
                Failure::new(
                    if err.kind() == io::ErrorKind::WouldBlock {
                        kind::PANE_BUSY
                    } else {
                        kind::AGENT_START_FAILED
                    },
                    err.to_string(),
                )
            })?;
        // This lock covers the single enqueue and name reservation; a second launch
        // cannot enter before the first has become visible to every client.
        self.agent_control.names.insert(
            pane_id,
            ManagedAgent {
                name,
                kind: agent,
                instance,
                deadline: Some(deadline),
                pending: true,
                observed: false,
            },
        );
        Ok(Settled::Waiting(self.agent_waiter(
            pane_id,
            agent,
            ready_states(agent),
            false,
            true,
            deadline,
        )?))
    }

    fn prompt_agent(&mut self, request: AgentPrompt) -> Result<Settled, Failure> {
        let AgentPrompt {
            target,
            text,
            until,
            timeout_ms,
        } = request;
        let deadline = deadline(timeout_ms)?;
        validate_until(until.as_deref())?;
        if text.len() > 1024 * 1024
            || text
                .chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
        {
            return Err(Failure::new(
                kind::INVALID_AGENT_PROMPT,
                "prompt exceeds 1 MiB or contains terminal control characters",
            ));
        }
        let info = self.resolve_agent(&target)?;
        if until.is_some() {
            reports_state(&info)?;
        }
        if info.chat.is_some() {
            return self.prompt_chat(info, text, until, deadline);
        }
        // An agent whose hooks are silent until its first turn is prompted blind
        // once; from then on its state is reported.
        let first_turn =
            info.agent.state == AgentState::Unknown && !info.agent.kind.spec().reports_at_startup;
        if info.launch_pending || (!info.agent.state.at_prompt() && !first_turn) {
            return Err(Failure::new(
                kind::AGENT_NOT_READY,
                "agent must be at its prompt before accepting one",
            ));
        }
        let runtime = self
            .terminals
            .get(info.pane_id)
            .expect("its Agent's Terminal");
        if runtime.running_agent() != Some(info.agent.kind) {
            return Err(Failure::new(
                kind::AGENT_NOT_RUNNING,
                "agent process changed before prompt submission",
            ));
        }
        runtime
            .submit(&text)
            .map_err(|err| Failure::new(kind::AGENT_PROMPT_FAILED, err.to_string()))?;
        match until {
            Some(until) => Ok(Settled::Waiting(self.agent_waiter(
                info.pane_id,
                info.agent.kind,
                until,
                true,
                false,
                deadline,
            )?)),
            None => Ok(Settled::Ready(info)),
        }
    }

    /// compat(0.3.6): a `condr` from before Chats prompts one with `PromptAgent`, and its
    /// message queues when the Agent is busy (ADR 0115). Delete this and refuse the Chat.
    fn prompt_chat(
        &mut self,
        info: AgentInfo,
        text: String,
        until: Option<Vec<AgentState>>,
        deadline: Instant,
    ) -> Result<Settled, Failure> {
        let id = MessageId::from_uuid(uuid::Uuid::new_v4());
        let by = Caller::app(Origin::Cli);
        let message = ChatSend::new(info.pane_id, id, vec![MessagePart::Text(text)], by);
        self.send_to_chat(message, Sender::user(Origin::Cli), None)?;
        let Some(until) = until else {
            let info = self.agent_info(info.pane_id);
            return Ok(Settled::Ready(info.expect("it was just sent to")));
        };
        // Its Turn may have begun already.
        let needs_change = self.agents.get(&info.pane_id) == Some(&info.agent);
        Ok(Settled::Waiting(self.agent_waiter(
            info.pane_id,
            info.agent.kind,
            until,
            needs_change,
            false,
            deadline,
        )?))
    }

    fn wait_agent(&mut self, request: AgentWait) -> Result<Settled, Failure> {
        let AgentWait {
            target,
            until,
            timeout_ms,
        } = request;
        let deadline = deadline(timeout_ms)?;
        validate_until(Some(&until))?;
        let info = self.resolve_agent(&target)?;
        reports_state(&info)?;
        Ok(Settled::Waiting(self.agent_waiter(
            info.pane_id,
            info.agent.kind,
            until,
            false,
            false,
            deadline,
        )?))
    }

    fn agent_terminal_instance(&self, pane_id: PaneId) -> Result<u64, Failure> {
        if self.chats.contains(pane_id) {
            return Ok(CHAT_INSTANCE);
        }
        self.terminals
            .running(pane_id)
            .map(|(instance, _)| instance)
            .or_else(|| self.handover_terminal(pane_id))
            .filter(|_| self.session.pane(pane_id).is_some())
            .ok_or_else(|| {
                Failure::new(
                    kind::PANE_NOT_RUNNING,
                    format!("Pane {} has no live Terminal", pane_id.as_u64()),
                )
            })
    }

    pub(super) fn agent_info(&self, pane_id: PaneId) -> Option<AgentInfo> {
        self.agent_terminal_instance(pane_id).ok()?;
        let managed = self.agent_control.names.get(&pane_id);
        let kind = self
            .agent_control
            .live
            .get(&pane_id)
            .copied()
            .or_else(|| managed.map(|agent| agent.kind))
            .or_else(|| self.handover_agent(pane_id))?;
        let agent = self
            .agents
            .get(&pane_id)
            .cloned()
            .filter(|agent| agent.kind == kind)
            .unwrap_or(AgentSnapshot {
                session_id: None,
                kind,
                state: AgentState::Unknown,
                detail: None,
            });
        Some(AgentInfo {
            pane_id,
            name: managed.map(|agent| agent.name.clone()),
            agent,
            launch_pending: managed.is_some_and(|agent| agent.pending)
                || self.chats.is_starting(pane_id)
                || self.handover_agent(pane_id).is_some(),
            chat: self.chats.listed(pane_id),
        })
    }

    fn resolve_agent(&self, target: &str) -> Result<AgentInfo, Failure> {
        let pane_id = target
            .parse::<u64>()
            .ok()
            .map(PaneId::from_u64)
            .or_else(|| {
                self.agent_control
                    .names
                    .iter()
                    .find_map(|(pane, agent)| (agent.name == target).then_some(*pane))
            });
        pane_id
            .and_then(|pane| self.agent_info(pane))
            .ok_or_else(|| {
                Failure::new(
                    kind::AGENT_NOT_FOUND,
                    format!("no agent named {target} or in that Pane"),
                )
            })
    }

    fn agent_waiter(
        &self,
        pane_id: PaneId,
        kind: AgentKind,
        until: Vec<AgentState>,
        needs_change: bool,
        starting: bool,
        deadline: Instant,
    ) -> Result<AgentWaiter, Failure> {
        Ok(AgentWaiter {
            pane_id,
            instance: self.agent_terminal_instance(pane_id)?,
            generation: self
                .agent_control
                .generations
                .get(&pane_id)
                .copied()
                .unwrap_or_default(),
            kind,
            until,
            needs_change,
            starting,
            deadline,
        })
    }

    /// Called with process evidence before publishing the display snapshot. Exit Idle
    /// remains available to the GUI but cannot satisfy an orchestration wait.
    pub(super) fn agent_process_update(&mut self, pane_id: PaneId, next: Option<AgentKind>) {
        let previous = self.agent_control.live.get(&pane_id).copied();
        if next.is_some() {
            self.agent_control.resumes.remove(&pane_id);
            self.terminals.remove_input(pane_id, InputKind::Resume);
        }
        match next {
            Some(kind) => {
                self.agent_control.live.insert(pane_id, kind);
            }
            None => {
                self.agent_control.live.remove(&pane_id);
            }
        }
        if previous.is_some() && previous != next {
            *self.agent_control.generations.entry(pane_id).or_default() += 1;
        }
        if let Some(managed) = self.agent_control.names.get_mut(&pane_id) {
            if (managed.observed && next != Some(managed.kind))
                || next.is_some_and(|kind| kind != managed.kind)
            {
                self.agent_control.names.remove(&pane_id);
            } else if next == Some(managed.kind) {
                managed.observed = true;
            }
        }
    }

    /// Only a turn moving answers a wait for the turn a prompt started; see
    /// `apply_agent_refresh`.
    pub(super) fn agent_changed(&mut self, pane_id: PaneId, turn_moved: bool) {
        if turn_moved {
            for (wait, _) in self
                .agent_control
                .waiters
                .values_mut()
                .filter(|(wait, _)| wait.pane_id == pane_id)
            {
                wait.needs_change = false;
            }
        }
        if let Some(managed) = self.agent_control.names.get_mut(&pane_id)
            && managed.observed
            && self
                .agents
                .get(&pane_id)
                .is_some_and(|agent| ready_states(agent.kind).contains(&agent.state))
        {
            managed.pending = false;
            managed.deadline = None;
        }
        self.complete_agent_waits();
        self.group_agent_changed(pane_id);
    }

    fn agent_wait_result(&self, wait: &AgentWaiter) -> Option<Result<AgentInfo, Failure>> {
        if self.agent_terminal_instance(wait.pane_id).ok() != Some(wait.instance)
            || self
                .agent_control
                .generations
                .get(&wait.pane_id)
                .copied()
                .unwrap_or_default()
                != wait.generation
        {
            return Some(Err(Failure::new(
                kind::AGENT_NOT_RUNNING,
                "agent or Terminal exited or was replaced",
            )));
        }
        let Some(info) = self.agent_info(wait.pane_id) else {
            return Some(Err(Failure::new(
                kind::AGENT_NOT_RUNNING,
                "agent exited while waiting",
            )));
        };
        if info.agent.kind != wait.kind {
            return Some(Err(Failure::new(
                kind::AGENT_CHANGED,
                "a different agent occupies the Pane",
            )));
        }
        if !wait.needs_change && !info.launch_pending && wait.until.contains(&info.agent.state) {
            // A Chat's Agent is there without a process.
            if info.chat.is_none()
                && self
                    .terminals
                    .get(wait.pane_id)
                    .and_then(TerminalRuntime::running_agent)
                    != Some(wait.kind)
            {
                return Some(Err(Failure::new(
                    kind::AGENT_NOT_RUNNING,
                    "agent process exited before becoming ready",
                )));
            }
            if wait.starting && matches!(info.agent.state, AgentState::Blocked | AgentState::Error)
            {
                return Some(Err(Failure::new(
                    kind::AGENT_NOT_READY,
                    "agent started but needs input or failed; its name remains available",
                )));
            }
            return Some(Ok(info));
        }
        None
    }

    pub(super) fn complete_agent_waits(&mut self) {
        let completed = self
            .agent_control
            .waiters
            .iter()
            .filter_map(|(client_id, (wait, _))| {
                self.agent_wait_result(wait)
                    .map(|result| (*client_id, result))
            })
            .collect::<Vec<_>>();
        for (client_id, result) in completed {
            let (_, respond) = self
                .agent_control
                .waiters
                .remove(&client_id)
                .expect("registered agent wait");
            respond.answer(result);
        }
    }

    pub(super) fn expire_agent_operations(&mut self, now: Instant) {
        let expired = self
            .agent_control
            .waiters
            .iter()
            .filter_map(|(client_id, (wait, _))| {
                if self.agent_terminal_instance(wait.pane_id).ok() != Some(wait.instance) {
                    Some((
                        *client_id,
                        Failure::new(kind::AGENT_NOT_RUNNING, "Terminal closed while waiting"),
                    ))
                } else if now >= wait.deadline {
                    Some((
                        *client_id,
                        Failure::new(
                            kind::AGENT_TIMEOUT,
                            format!("timed out waiting for Pane {}", wait.pane_id.as_u64()),
                        ),
                    ))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        for (client_id, failure) in expired {
            let (_, respond) = self
                .agent_control
                .waiters
                .remove(&client_id)
                .expect("registered agent wait");
            respond.fail(failure);
        }
        let stale = self
            .agent_control
            .names
            .iter()
            .filter_map(|(pane_id, agent)| {
                (self.agent_terminal_instance(*pane_id).ok() != Some(agent.instance)
                    || agent.deadline.is_some_and(|deadline| now >= deadline))
                .then_some(*pane_id)
            })
            .collect::<Vec<_>>();
        for pane_id in stale {
            self.agent_control.names.remove(&pane_id);
        }
    }

    pub(super) fn stop_agent_waits(&mut self) {
        for (_, (_, respond)) in self.agent_control.waiters.drain() {
            respond.fail(Failure::new(kind::SERVER_STOPPING, "Server is stopping"));
        }
    }

    /// The connection closed: its wait goes, answered into the closed connection rather
    /// than dropped as if forgotten.
    pub(super) fn agent_connection_closed(&mut self, client_id: u64) {
        self.marked_unread.retain(|_, marker| *marker != client_id);
        if let Some((_, respond)) = self.agent_control.waiters.remove(&client_id) {
            respond.fail(Failure::new(
                kind::AGENT_NOT_RUNNING,
                "the connection closed",
            ));
        }
    }

    /// The Pane closed: its Agent, a `Done` no one looked at, and what the Server meant to
    /// type into it go.
    pub(super) fn agent_pane_closed(&mut self, pane_id: PaneId) {
        self.agents.remove(&pane_id);
        self.agent_unseen.remove(&pane_id);
        self.marked_unread.remove(&pane_id);
        self.forget_agent_control(pane_id);
    }

    /// Forgets a Pane's worktree setup and Agent tracking once its Terminal is gone or
    /// replaced; what waited to be typed went with the Terminal.
    pub(super) fn forget_agent_control(&mut self, pane_id: PaneId) {
        self.worktree_setups.remove(&pane_id);
        self.agent_control.resumes.remove(&pane_id);
        self.agent_control.names.remove(&pane_id);
        self.agent_control.live.remove(&pane_id);
        self.agent_control.generations.remove(&pane_id);
    }
}

/// The states that end a launch: the agent reported a turn boundary or a request, or it
/// is one whose hooks say nothing until prompted and its process has been identified.
fn ready_states(kind: AgentKind) -> Vec<AgentState> {
    let mut states = AgentState::SETTLED.to_vec();
    if !kind.spec().reports_at_startup {
        states.push(AgentState::Unknown);
    }
    states
}

/// A wait on an agent recognized only could end in nothing but its timeout: it stays
/// `Unknown` (ADR 0035), but in a Chat, whose protocol tells (ADR 0115).
fn reports_state(info: &AgentInfo) -> Result<(), Failure> {
    let agent = info.agent.kind;
    if info.chat.is_some() || agent.spec().hooks().is_some() {
        return Ok(());
    }
    Err(Failure::new(
        kind::AGENT_REPORTS_NO_STATE,
        format!("{} is recognized only and reports no state", agent.label()),
    ))
}

fn check_name(name: &str) -> Result<(), Failure> {
    if valid_name(name) {
        return Ok(());
    }
    Err(Failure::new(
        kind::INVALID_AGENT_NAME,
        "agent name must match [a-z][a-z0-9_-]{0,31}",
    ))
}

fn valid_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name.as_bytes()[0].is_ascii_lowercase()
        && name
            .bytes()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, b'_' | b'-'))
}

fn deadline(timeout_ms: u64) -> Result<Instant, Failure> {
    if timeout_ms > MAX_AGENT_WAIT_MS {
        return Err(Failure::new(
            kind::INVALID_AGENT_TIMEOUT,
            format!("agent timeout must be at most {MAX_AGENT_WAIT_MS} ms"),
        ));
    }
    Ok(Instant::now() + Duration::from_millis(timeout_ms))
}

fn validate_until(until: Option<&[AgentState]>) -> Result<(), Failure> {
    if until.is_some_and(|until| until.is_empty() || until.len() > 6) {
        return Err(Failure::new(
            kind::INVALID_AGENT_STATE,
            "wait requires between one and six states",
        ));
    }
    Ok(())
}

/// One `AgentService` Call (ADR 0104). A start may wait for a fresh shell's first prompt,
/// which the connection's loop must not (ADR 0059); the others answer on it, in the order
/// they came, which a 0.3.3 Client pairs its id-less `AgentResult`s by, compat(0.3.3). Says
/// whether the connection must close.
pub(super) fn serve(requester: &Requester, call: AgentCall) -> bool {
    let Requester {
        state,
        lifecycle,
        client_id,
        ..
    } = requester;
    match call {
        AgentCall::AgentHooks(request, respond) => hooks(requester, request, respond),
        AgentCall::AgentSkill(request, respond) => skill(requester, request, respond),
        AgentCall::ListAvailableAgents((), respond) => {
            let installations = condr_core::agent_discovery::discover();
            let result = admitted(state, lifecycle, *client_id).map(|_| installations);
            respond.answer(result)
        }
        AgentCall::ListAgents((), respond) => {
            let result = admitted(state, lifecycle, *client_id).map(|state| state.list_agents());
            respond.answer(result)
        }
        AgentCall::SetAgentUnread(request, respond) => {
            let result = state.lock().or_abort().mark_unread(*client_id, request);
            respond.answer(result)
        }
        AgentCall::PromptAgent(request, respond) => match admitted(state, lifecycle, *client_id) {
            Ok(mut state) => {
                let settled = state.prompt_agent(request);
                state.settle(*client_id, settled, respond)
            }
            Err(failure) => respond.fail(failure),
        },
        AgentCall::WaitAgent(request, respond) => match admitted(state, lifecycle, *client_id) {
            Ok(mut state) => {
                let settled = state.wait_agent(request);
                state.settle(*client_id, settled, respond)
            }
            Err(failure) => respond.fail(failure),
        },
        AgentCall::StartAgent(request, respond) => {
            let (state, lifecycle, client_id) =
                (Arc::clone(state), Arc::clone(lifecycle), *client_id);
            // Answered there, or by a waiter once the Agent is ready.
            requester.off_loop_respond(Shutdown::Abandons, respond, move |respond| {
                start(&state, &lifecycle, client_id, request, respond);
            })
        }
    }
}

/// The state, locked for an Agent request this connection may make now: not while the
/// Server stops, nor while the connection's one wait runs.
fn admitted<'a>(
    state: &'a Mutex<RuntimeState>,
    lifecycle: &ServerLifecycle,
    client_id: u64,
) -> Result<std::sync::MutexGuard<'a, RuntimeState>, Failure> {
    let state = state.lock().or_abort();
    if lifecycle.is_stopping() {
        return Err(refused());
    }
    if state.agent_control.waiters.contains_key(&client_id) {
        return Err(Failure::new(
            kind::AGENT_WAIT_PENDING,
            "this connection already has an agent wait",
        ));
    }
    Ok(state)
}

/// Starts an Agent once a fresh Pane's shell reaches its first prompt, waiting for that up
/// to the start's own timeout (ADR 0059). One that goes on with a past conversation does so
/// in that one's folder (ADR 0115).
fn start(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    client_id: u64,
    mut request: AgentStart,
    respond: Respond<AgentInfo>,
) {
    #[cfg(test)]
    RuntimeState::panic_if_injected(state, "agent-start", request.pane_id.as_u64());
    let installations = launch::installed(state);
    if request.conversation.is_some() {
        match chats::resume_in_shell(state, lifecycle, &request) {
            Ok(args) => {
                request.args.splice(0..0, args);
            }
            Err(failure) => {
                respond.fail(failure);
                return;
            }
        }
    }
    let waited_until =
        Instant::now() + Duration::from_millis(request.timeout_ms.min(MAX_AGENT_WAIT_MS));
    let probe = loop {
        let probe = {
            let state = state.lock().or_abort();
            state
                .terminals
                .running(request.pane_id)
                .map(|(instance, terminal)| (instance, terminal.launch_probe()))
        };
        match &probe {
            Some((_, launch))
                if launch.readiness() == ShellReadiness::Starting
                    && Instant::now() < waited_until =>
            {
                thread::sleep(PROMPT_POLL_INTERVAL);
            }
            _ => break probe,
        }
    };
    let launch = probe.and_then(|(instance, probe)| {
        installations
            .iter()
            .find(|installation| installation.kind == request.kind)
            .map(|installation| (instance, probe.command(installation, &request.args)))
    });
    match admitted(state, lifecycle, client_id) {
        Ok(mut state) => {
            let settled = state.start_agent(request, launch);
            state.settle(client_id, settled, respond);
        }
        Err(failure) => {
            respond.fail(failure);
        }
    }
}
