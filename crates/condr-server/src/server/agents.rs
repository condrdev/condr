use std::collections::HashMap;

use condr_core::protocol::{AgentCommand, AgentError, AgentInfo, AgentResponse};
use condr_core::{AgentKind, AgentState};

use super::pane_input::{End, InputKind, PendingInput, Step, Then};
use super::*;

const MAX_AGENT_TIMEOUT_MS: u64 = 300_000;

#[derive(Default)]
pub(super) struct AgentControl {
    resumes: HashMap<PaneId, RestoringAgent>,
    names: HashMap<PaneId, ManagedAgent>,
    live: HashMap<PaneId, AgentKind>,
    generations: HashMap<PaneId, u64>,
    pub(super) waiters: HashMap<u64, AgentWaiter>,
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
    outbound: ClientWriter,
}

fn error(code: &str, message: impl Into<String>) -> AgentError {
    AgentError {
        code: code.into(),
        message: message.into(),
    }
}

fn reply(outbound: &ClientWriter, result: Result<AgentResponse, AgentError>) {
    let message = ServerMessage::AgentResult { result };
    match frame_message(&message) {
        Ok(data) => {
            let _ = outbound.send_reliable(data);
        }
        Err(err) => {
            queue_message(
                outbound,
                ServerMessage::AgentResult {
                    result: Err(error("agent_response_failed", err.to_string())),
                },
            );
        }
    }
}

/// Accepts a Hooks operation before touching configuration or invoking an agent CLI.
/// Once accepted, shutdown waits for its real result; disk I/O holds no Session lock. It
/// answers on the loop: `AgentResult` has no request id, so a Client pairs Hooks' and
/// Available's answers by the order it asked.
pub(super) fn handle_hooks(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    agent: AgentKind,
    action: condr_core::agent_hooks::HooksAction,
) -> bool {
    let Requester {
        state,
        lifecycle,
        outbound,
        ..
    } = requester;
    let operation = {
        let state = state.lock().or_abort();
        (server_id == state.server_id && session_id == state.session_id)
            .then(|| lifecycle.begin_operation())
            .flatten()
    };
    let Some(_operation) = operation else {
        reply(
            outbound,
            Err(error(
                "invalid_agent_request",
                "unknown Server/Session or Server is stopping",
            )),
        );
        return false;
    };
    let result = condr_core::agent_hooks::HookTarget::local()
        .ok_or_else(|| error("no_home_directory", "cannot locate the home directory"))
        .and_then(|target| {
            condr_core::agent_hooks::run(&target, agent, action)
                .map(AgentResponse::Hooks)
                .map_err(|err| {
                    error(
                        match err.kind() {
                            io::ErrorKind::InvalidData => "hooks_config_invalid",
                            _ => "io",
                        },
                        err.to_string(),
                    )
                })
        });
    reply(outbound, result);
    false
}

/// A recovered Pane's Agent resume, typed once its shell is at the prompt (ADR 0005). It
/// looks at the shell only every `RESUME_RETRY_INTERVAL`.
struct ResumeInput {
    resume: condr_core::AgentResume,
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
        Step::Type(format!(
            "{} {}",
            self.resume.kind.spec().executable,
            self.resume.args().join(" "),
        ))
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

/// After a resume was typed, from the Pane's probe: one whose Agent has not appeared by
/// its deadline is reported. Whether it is still watched.
pub(super) fn watch_resume(
    state: &Arc<Mutex<RuntimeState>>,
    pane_id: PaneId,
    instance_id: u64,
) -> bool {
    let mut state = state.lock().or_abort();
    if !state.terminal_is_current(pane_id, instance_id) || !state.resume_reserved(pane_id) {
        return false;
    }
    let restoring = &state.agent_control.resumes[&pane_id];
    if !restoring.submitted || Instant::now() < restoring.deadline {
        return true;
    }
    state.report_resume_failure(pane_id, "agent resume timed out");
    state.agent_control.resumes.remove(&pane_id);
    false
}

impl RuntimeState {
    pub(super) fn queue_agent_resumes(&mut self) {
        for pane_id in self
            .terminals
            .iter()
            .map(|(pane_id, _)| pane_id)
            .collect::<Vec<_>>()
        {
            let Some(resume) = self
                .session
                .pane(pane_id)
                .and_then(|pane| pane.agent_resume())
            else {
                continue;
            };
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
                    resume: resume.clone(),
                    deadline,
                    next_check: Instant::now(),
                }),
            );
        }
    }

    /// Whether `pane_id` holds a resume reservation with no Agent running there yet.
    fn resume_reserved(&self, pane_id: PaneId) -> bool {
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
            "Could not resume {}: {reason}. Retry with: {} {}",
            resume.kind.label(),
            resume.kind.spec().executable,
            resume.args().join(" "),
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
        if self.session.set_pane_agent_resume(pane_id, resume) {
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

    pub(super) fn handle_agent(
        &mut self,
        client_id: u64,
        outbound: &ClientWriter,
        command: AgentCommand,
        installations: Vec<condr_core::agent_discovery::AgentInstallation>,
        launch: Option<(u64, io::Result<String>)>,
    ) {
        if self.agent_control.waiters.contains_key(&client_id) {
            reply(
                outbound,
                Err(error(
                    "agent_wait_pending",
                    "this connection already has an agent wait",
                )),
            );
            return;
        }
        match self.agent_request(client_id, outbound, command, installations, launch) {
            Ok(Some(response)) => reply(outbound, Ok(response)),
            Ok(None) => self.complete_agent_waits(),
            Err(error) => reply(outbound, Err(error)),
        }
    }

    fn agent_request(
        &mut self,
        client_id: u64,
        outbound: &ClientWriter,
        command: AgentCommand,
        installations: Vec<condr_core::agent_discovery::AgentInstallation>,
        launch: Option<(u64, io::Result<String>)>,
    ) -> Result<Option<AgentResponse>, AgentError> {
        match command {
            AgentCommand::Available => Ok(Some(AgentResponse::Available(installations))),
            // Answered by the connection before the Session lock is taken.
            AgentCommand::Hooks { .. } => Err(error(
                "invalid_agent_request",
                "hooks are handled outside the Session",
            )),
            AgentCommand::List => {
                let mut panes = self
                    .agent_control
                    .live
                    .keys()
                    .chain(self.agent_control.names.keys())
                    .copied()
                    .collect::<Vec<_>>();
                panes.sort_by_key(|pane| pane.as_u64());
                panes.dedup();
                Ok(Some(AgentResponse::List(
                    panes
                        .into_iter()
                        .filter_map(|pane| self.agent_info(pane))
                        .collect(),
                )))
            }
            AgentCommand::Start {
                name,
                kind,
                pane_id,
                args,
                timeout_ms,
            } => {
                if !valid_name(&name) {
                    return Err(error(
                        "invalid_agent_name",
                        "agent name must match [a-z][a-z0-9_-]{0,31}",
                    ));
                }
                let deadline = deadline(timeout_ms)?;
                if timeout_ms <= 3_000 {
                    return Err(error(
                        "invalid_agent_timeout",
                        "start timeout must exceed the 3000 ms detection grace",
                    ));
                }
                if args.iter().map(String::len).sum::<usize>() > 128 * 1024
                    || args.iter().any(|arg| arg.chars().any(char::is_control))
                {
                    return Err(error(
                        "invalid_agent_args",
                        "agent arguments exceed 128 KiB or contain control characters",
                    ));
                }
                self.expire_agent_operations(Instant::now());
                if self
                    .agent_control
                    .names
                    .values()
                    .any(|agent| agent.name == name)
                {
                    return Err(error(
                        "agent_name_in_use",
                        format!("agent name {name} is already in use"),
                    ));
                }
                self.setup_allows_agent(pane_id)?;
                let instance = self.agent_terminal_instance(pane_id)?;
                if self.agent_control.names.contains_key(&pane_id)
                    || self.agent_control.live.contains_key(&pane_id)
                    || self.agent_control.resumes.contains_key(&pane_id)
                {
                    return Err(error(
                        "pane_busy",
                        "Pane already contains an agent or a pending launch",
                    ));
                }
                let (launch_instance, prepared) = launch.ok_or_else(|| {
                    error(
                        "agent_unavailable",
                        format!(
                            "{} is not executable on the Server's PATH",
                            kind.spec().executable
                        ),
                    )
                })?;
                if launch_instance != instance {
                    return Err(error(
                        "pane_not_running",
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
                        error(
                            if err.kind() == io::ErrorKind::WouldBlock {
                                "pane_busy"
                            } else {
                                "agent_start_failed"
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
                        kind,
                        instance,
                        deadline: Some(deadline),
                        pending: true,
                        observed: false,
                    },
                );
                self.add_agent_wait(
                    client_id,
                    outbound,
                    pane_id,
                    kind,
                    ready_states(kind),
                    false,
                    true,
                    deadline,
                )?;
                Ok(None)
            }
            AgentCommand::Prompt {
                target,
                text,
                until,
                timeout_ms,
            } => {
                let deadline = deadline(timeout_ms)?;
                validate_until(until.as_deref())?;
                if text.len() > 1024 * 1024
                    || text
                        .chars()
                        .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
                {
                    return Err(error(
                        "invalid_agent_prompt",
                        "prompt exceeds 1 MiB or contains terminal control characters",
                    ));
                }
                let info = self.resolve_agent(&target)?;
                if until.is_some() {
                    reports_state(info.agent.kind)?;
                }
                // An agent whose hooks are silent until its first turn is prompted blind
                // once; from then on its state is reported.
                let first_turn = info.agent.state == AgentState::Unknown
                    && !info.agent.kind.spec().reports_at_startup;
                if info.launch_pending || (!info.agent.state.at_prompt() && !first_turn) {
                    return Err(error(
                        "agent_not_ready",
                        "agent must be at its prompt before accepting one",
                    ));
                }
                let runtime = self
                    .terminals
                    .get(info.pane_id)
                    .expect("its Agent's Terminal");
                if runtime.running_agent() != Some(info.agent.kind) {
                    return Err(error(
                        "agent_not_running",
                        "agent process changed before prompt submission",
                    ));
                }
                runtime
                    .submit(&text)
                    .map_err(|err| error("agent_prompt_failed", err.to_string()))?;
                if let Some(until) = until {
                    self.add_agent_wait(
                        client_id,
                        outbound,
                        info.pane_id,
                        info.agent.kind,
                        until,
                        true,
                        false,
                        deadline,
                    )?;
                    Ok(None)
                } else {
                    Ok(Some(AgentResponse::Ready(info)))
                }
            }
            AgentCommand::Wait {
                target,
                until,
                timeout_ms,
            } => {
                let deadline = deadline(timeout_ms)?;
                validate_until(Some(&until))?;
                let info = self.resolve_agent(&target)?;
                reports_state(info.agent.kind)?;
                self.add_agent_wait(
                    client_id,
                    outbound,
                    info.pane_id,
                    info.agent.kind,
                    until,
                    false,
                    false,
                    deadline,
                )?;
                Ok(None)
            }
        }
    }

    fn agent_terminal_instance(&self, pane_id: PaneId) -> Result<u64, AgentError> {
        self.terminals
            .running(pane_id)
            .map(|(instance, _)| instance)
            .filter(|_| self.session.pane(pane_id).is_some())
            .ok_or_else(|| {
                error(
                    "pane_not_running",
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
            .or_else(|| managed.map(|agent| agent.kind))?;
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
            launch_pending: managed.is_some_and(|agent| agent.pending),
        })
    }

    fn resolve_agent(&self, target: &str) -> Result<AgentInfo, AgentError> {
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
                error(
                    "agent_not_found",
                    format!("no agent named {target} or in that Pane"),
                )
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn add_agent_wait(
        &mut self,
        client_id: u64,
        outbound: &ClientWriter,
        pane_id: PaneId,
        kind: AgentKind,
        until: Vec<AgentState>,
        needs_change: bool,
        starting: bool,
        deadline: Instant,
    ) -> Result<(), AgentError> {
        let instance = self.agent_terminal_instance(pane_id)?;
        self.agent_control.waiters.insert(
            client_id,
            AgentWaiter {
                pane_id,
                instance,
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
                outbound: outbound.clone(),
            },
        );
        Ok(())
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
            for wait in self
                .agent_control
                .waiters
                .values_mut()
                .filter(|wait| wait.pane_id == pane_id)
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
        self.team_agent_changed(pane_id);
    }

    fn agent_wait_result(&self, wait: &AgentWaiter) -> Option<Result<AgentResponse, AgentError>> {
        if self.agent_terminal_instance(wait.pane_id).ok() != Some(wait.instance)
            || self
                .agent_control
                .generations
                .get(&wait.pane_id)
                .copied()
                .unwrap_or_default()
                != wait.generation
        {
            return Some(Err(error(
                "agent_not_running",
                "agent or Terminal exited or was replaced",
            )));
        }
        let Some(info) = self.agent_info(wait.pane_id) else {
            return Some(Err(error(
                "agent_not_running",
                "agent exited while waiting",
            )));
        };
        if info.agent.kind != wait.kind {
            return Some(Err(error(
                "agent_changed",
                "a different agent occupies the Pane",
            )));
        }
        if !wait.needs_change && !info.launch_pending && wait.until.contains(&info.agent.state) {
            if self
                .terminals
                .get(wait.pane_id)
                .and_then(TerminalRuntime::running_agent)
                != Some(wait.kind)
            {
                return Some(Err(error(
                    "agent_not_running",
                    "agent process exited before becoming ready",
                )));
            }
            if wait.starting && matches!(info.agent.state, AgentState::Blocked | AgentState::Error)
            {
                return Some(Err(error(
                    "agent_not_ready",
                    "agent started but needs input or failed; its name remains available",
                )));
            }
            return Some(Ok(AgentResponse::Ready(info)));
        }
        None
    }

    pub(super) fn complete_agent_waits(&mut self) {
        let completed = self
            .agent_control
            .waiters
            .iter()
            .filter_map(|(client_id, wait)| {
                self.agent_wait_result(wait)
                    .map(|result| (*client_id, result))
            })
            .collect::<Vec<_>>();
        for (client_id, result) in completed {
            let wait = self
                .agent_control
                .waiters
                .remove(&client_id)
                .expect("registered agent wait");
            reply(&wait.outbound, result);
        }
    }

    pub(super) fn expire_agent_operations(&mut self, now: Instant) {
        let expired = self
            .agent_control
            .waiters
            .iter()
            .filter_map(|(client_id, wait)| {
                if self.agent_terminal_instance(wait.pane_id).ok() != Some(wait.instance) {
                    Some((
                        *client_id,
                        error("agent_not_running", "Terminal closed while waiting"),
                    ))
                } else if now >= wait.deadline {
                    Some((
                        *client_id,
                        error(
                            "agent_timeout",
                            format!("timed out waiting for Pane {}", wait.pane_id.as_u64()),
                        ),
                    ))
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        for (client_id, error) in expired {
            let wait = self
                .agent_control
                .waiters
                .remove(&client_id)
                .expect("registered agent wait");
            reply(&wait.outbound, Err(error));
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
        for (_, wait) in self.agent_control.waiters.drain() {
            reply(
                &wait.outbound,
                Err(error("server_stopping", "Server is stopping")),
            );
        }
    }

    /// The Pane closed: its Agent, a `Done` no one looked at, and what the Server meant to
    /// type into it go.
    pub(super) fn agent_pane_closed(&mut self, pane_id: PaneId) {
        self.agents.remove(&pane_id);
        self.agent_unseen.remove(&pane_id);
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
/// `Unknown` (ADR 0035).
fn reports_state(kind: AgentKind) -> Result<(), AgentError> {
    if kind.spec().hooks().is_some() {
        return Ok(());
    }
    Err(error(
        "agent_reports_no_state",
        format!("{} is recognized only and reports no state", kind.label()),
    ))
}

fn valid_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name.as_bytes()[0].is_ascii_lowercase()
        && name
            .bytes()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || matches!(ch, b'_' | b'-'))
}

fn deadline(timeout_ms: u64) -> Result<Instant, AgentError> {
    if timeout_ms > MAX_AGENT_TIMEOUT_MS {
        return Err(error(
            "invalid_agent_timeout",
            "agent timeout must be at most 300000 ms",
        ));
    }
    Ok(Instant::now() + Duration::from_millis(timeout_ms))
}

fn validate_until(until: Option<&[AgentState]>) -> Result<(), AgentError> {
    if until.is_some_and(|until| until.is_empty() || until.len() > 6) {
        return Err(error(
            "invalid_agent_state",
            "wait requires between one and six states",
        ));
    }
    Ok(())
}

/// Any `AgentCommand` but `Hooks`. A start may wait for a fresh shell's first prompt,
/// which the connection's loop must not (ADR 0059); the others answer on it, in the order
/// they came, since an `AgentResult` carries no request id. Says whether the connection
/// must close.
pub(super) fn request(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    command: AgentCommand,
) -> bool {
    let Requester {
        state,
        lifecycle,
        outbound,
        client_id,
        ..
    } = requester;
    if !matches!(command, AgentCommand::Start { .. }) {
        agent_request(
            state, lifecycle, outbound, *client_id, server_id, session_id, command,
        );
        return false;
    }
    let (state, lifecycle, outbound, client_id) = (
        Arc::clone(state),
        Arc::clone(lifecycle),
        outbound.clone(),
        *client_id,
    );
    requester.off_loop(
        Shutdown::Abandons,
        move || {
            agent_request(
                &state, &lifecycle, &outbound, client_id, server_id, session_id, command,
            );
            // Answered there, or by a waiter once the Agent reaches its state.
            None
        },
        |message| {
            Some(ServerMessage::AgentResult {
                result: Err(error("internal_error", message)),
            })
        },
    )
}

/// Answers one `AgentCommand`. A start first waits, up to its own timeout, for a fresh
/// Pane's shell to reach its first prompt (ADR 0059).
fn agent_request(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &ServerLifecycle,
    outbound: &ClientWriter,
    client_id: u64,
    server_id: ServerId,
    session_id: SessionId,
    command: condr_core::protocol::AgentCommand,
) {
    #[cfg(test)]
    if let condr_core::protocol::AgentCommand::Start { pane_id, .. } = &command {
        RuntimeState::panic_if_injected(state, "agent-start", pane_id.as_u64());
    }
    let installations = if matches!(
        command,
        condr_core::protocol::AgentCommand::Available
            | condr_core::protocol::AgentCommand::Start { .. }
    ) {
        condr_core::agent_discovery::discover()
    } else {
        Vec::new()
    };
    let launch = if let condr_core::protocol::AgentCommand::Start {
        pane_id,
        kind,
        ref args,
        timeout_ms,
        ..
    } = command
    {
        let waited_until = Instant::now() + Duration::from_millis(timeout_ms.min(300_000));
        let probe = loop {
            let probe = {
                let state = state.lock().or_abort();
                state
                    .terminals
                    .running(pane_id)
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
        probe.and_then(|(instance, probe)| {
            installations
                .iter()
                .find(|installation| installation.kind == kind)
                .map(|installation| (instance, probe.command(installation, args)))
        })
    } else {
        None
    };
    let mut state = state.lock().or_abort();
    if server_id != state.server_id || session_id != state.session_id || lifecycle.is_stopping() {
        queue_message(
            outbound,
            ServerMessage::AgentResult {
                result: Err(condr_core::protocol::AgentError {
                    code: "invalid_agent_request".into(),
                    message: "unknown Server/Session or Server is stopping".into(),
                }),
            },
        );
    } else {
        state.handle_agent(client_id, outbound, command, installations, launch);
    }
}
