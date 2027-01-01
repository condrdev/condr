//! The same conversation from a terminal to a Chat and back, in one Pane (ADR 0115). Never
//! both at once: the old side has ended, with all it started, before the new one begins, and
//! until then the Session still has the old one, which a restart goes on with.

use super::super::*;
use super::adapter::{Protocol, RecordRead};
use super::chat::Chat;
use super::{ChatProcess, open, stopping};
use condr_core::chat::{ChatPhase, ChatProblemKind};
use condr_core::protocol::{Failure, Handover, HandoverProgress, Watch, kind};
use condr_core::{
    AgentKind, AgentResume, AgentState, ChatContent, PaneContent, TerminalLaunchProbe,
};

/// How long what the old side's CLI left behind may keep the conversation. Codex's shared
/// server lets go some 60 seconds after its terminal has gone.
const LET_GO: Duration = Duration::from_secs(90);
/// How often it is asked, each time by a process of its own.
const ASK_AGAIN: Duration = Duration::from_secs(2);
/// How long an Agent runs that says nothing of its state before it counts as there.
const QUIET: Duration = Duration::from_secs(3);
/// The same on Windows in a shell that does not mark its commands' ends, `cmd.exe` say: only
/// the next look at the process table, five seconds after the last, tells that it has ended.
const QUIET_UNMARKED: Duration = Duration::from_secs(6);
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// A Pane between its two sides.
pub(super) struct UnderWay {
    client: u64,
    /// `None` once its Client cancelled or left.
    watch: Option<Watch<HandoverProgress>>,
    /// Whom the Pane is with, also while neither side has it.
    agent: Option<AgentKind>,
    /// The instance of the terminal that has ended for it.
    terminal: Option<u64>,
    cancelled: bool,
    /// The Pane has its new side, which a cancel no longer undoes.
    committed: bool,
}

/// What stays of a Chat while its conversation goes on in a terminal: who said and answered
/// what, which no CLI records, and the messages nobody can tell of.
pub(super) struct Parked {
    pub(super) chat: Chat,
    name: Option<String>,
}

impl Parked {
    pub(super) fn new(chat: Chat, name: Option<String>) -> Self {
        Self { chat, name }
    }

    pub(super) fn has(&self, agent: AgentKind, session: Option<&str>) -> bool {
        self.chat.agent() == agent && self.chat.session() == session
    }
}

/// Why a handover went no further.
enum Stopped {
    Cancelled,
    Failed(Failure),
}

impl From<Failure> for Stopped {
    fn from(failure: Failure) -> Self {
        Self::Failed(failure)
    }
}

/// What a terminal leaves with.
struct Leaving {
    resume: AgentResume,
    /// Its Agent runs. Without one, a conversation that did not come up there goes back.
    lives: bool,
    /// Unless its shell has ended.
    terminal: Option<(u64, TerminalLaunchProbe)>,
    protocol: &'static dyn Protocol,
}

/// How a conversation goes on in a terminal.
struct Resuming {
    resume: AgentResume,
    directory: PathBuf,
    /// What was changed in the Chat, as arguments.
    settings: Vec<String>,
}

fn busy(why: impl Into<String>) -> Failure {
    Failure::new(kind::AGENT_BUSY, why)
}

fn rejected(why: impl Into<String>) -> Failure {
    Failure::new(kind::REJECTED, why)
}

fn failed(why: impl Into<String>) -> Stopped {
    Failure::new(kind::HANDOVER_FAILED, why).into()
}

fn hands_over(agent: AgentKind) -> Result<(), Failure> {
    match agent.chat() {
        None => Err(open::no_chat(agent)),
        Some(chat) if !chat.hands_over => Err(Failure::new(
            kind::CHAT_UNSUPPORTED,
            format!("{} is not handed over to or from a Chat", agent.label()),
        )),
        Some(_) => Ok(()),
    }
}

/// Says whether the connection must close.
pub(super) fn serve(
    requester: &Requester,
    request: Handover,
    watch: Watch<HandoverProgress>,
) -> bool {
    let Some(operation) = requester.lifecycle.begin_operation() else {
        return watch.fail(stopping());
    };
    let pane = request.pane;
    {
        let mut state = requester.state.lock().or_abort();
        if let Err(failure) = state.is_no_member(pane) {
            return watch.fail(failure);
        }
        if state.chats.handovers.contains_key(&pane) {
            return watch.fail(busy("the Pane's conversation is on its way already"));
        }
        let under_way = UnderWay {
            client: requester.client_id,
            watch: Some(watch),
            agent: None,
            terminal: None,
            cancelled: false,
            committed: false,
        };
        state.chats.handovers.insert(pane, under_way);
    }
    let handing = HandingOver {
        state: Arc::clone(&requester.state),
        lifecycle: Arc::clone(&requester.lifecycle),
        pane,
    };
    thread::spawn(move || {
        let _operation = operation;
        let run = || {
            if request.to_chat {
                handing.to_chat(request.end_others)
            } else {
                handing.to_terminal(request.end_others)
            }
        };
        let over = answer_or_fail(run, |_| Err(Failure::internal().into()));
        handing.over(over);
    });
    false
}

struct HandingOver {
    state: Arc<Mutex<RuntimeState>>,
    lifecycle: Arc<ServerLifecycle>,
    pane: PaneId,
}

impl HandingOver {
    fn locked(&self) -> std::sync::MutexGuard<'_, RuntimeState> {
        self.state.lock().or_abort()
    }

    fn tell(&self, step: HandoverProgress) {
        let mut state = self.locked();
        let under_way = state.chats.handovers.get_mut(&self.pane);
        if let Some(watch) = under_way.and_then(|under_way| under_way.watch.as_mut()) {
            let _ = watch.send(step);
        }
    }

    /// Whether the Pane may still go on to its new side.
    fn goes_on(&self) -> Result<(), Stopped> {
        if self.lifecycle.is_stopping() {
            return Err(stopping().into());
        }
        self.locked().handover_goes_on(self.pane)
    }

    fn over(&self, over: Result<(), Stopped>) {
        let mut state = self.locked();
        let under_way = state.chats.handovers.remove(&self.pane);
        state.handover_ended(self.pane);
        let watch = under_way.and_then(|under_way| under_way.watch);
        if let Err(Stopped::Failed(failure)) = &over {
            let pane = self.pane.as_u64();
            tracing::info!("Pane {pane} was not handed over: {}", failure.message);
        }
        if let Some(watch) = watch {
            let _ = match over {
                Ok(()) => watch.done(HandoverProgress::Done),
                Err(Stopped::Cancelled) => watch.end(),
                Err(Stopped::Failed(failure)) => watch.fail(failure),
            };
        }
    }

    /// Commits the Pane's other side in one step.
    fn commit(
        &self,
        put: impl FnOnce(&mut RuntimeState) -> Result<LayoutEffect, Stopped>,
    ) -> Result<(), Stopped> {
        let mut refused = None;
        let committed = Layouts::own(&self.state, &self.lifecycle).commit(|state| {
            put(state).map_err(|stopped| {
                refused = Some(stopped);
                String::new()
            })
        });
        match (committed, refused) {
            (Ok(_), _) => Ok(()),
            (Err(_), Some(stopped)) => Err(stopped),
            (Err(_), None) if self.lifecycle.is_stopping() => Err(stopping().into()),
            (Err(reason), None) => Err(rejected(reason).into()),
        }
    }

    fn to_chat(&self, end_others: bool) -> Result<(), Stopped> {
        let leaving = self.locked().terminal_leaves(self.pane)?;
        let agent = leaving.resume.kind;
        launch::installation(&self.state, agent).map_err(Failure::from)?;
        let runs = match &leaving.terminal {
            Some((_, probe)) => Some(
                probe
                    .shell_runs(leaving.lives.then_some(agent))
                    .ok_or_else(|| busy("the Agent is not in front in its terminal"))?,
            ),
            None => None,
        };
        let (directory, others) =
            runs.map_or((None, Vec::new()), |runs| (runs.directory, runs.others));
        let directory = self.locked().chat_directory(self.pane, &leaving, directory);
        let session = &leaving.resume.session_id;
        // Claude Code names a conversation as it starts, and has none before a message.
        if leaving
            .protocol
            .record(&directory, session, None, &mut |_| {})
            == RecordRead::Gone
        {
            let message = format!("nothing was said to {} yet", agent.label());
            return Err(Failure::new(kind::NO_CONVERSATION, message).into());
        }
        if !end_others && !others.is_empty() {
            let others = others.join(", ");
            let message = format!("the terminal's shell also runs {others}, which would end");
            let failure = Failure::new(kind::OTHER_PROCESSES, message);
            return Err(failure.with_detail("processes", others).into());
        }

        let terminal = {
            let mut state = self.locked();
            // Its Agent may have begun on something meanwhile.
            let now = state.terminal_leaves(self.pane)?;
            let instance = |leaving: &Leaving| leaving.terminal.as_ref().map(|(of, _)| *of);
            if (&now.resume, instance(&now)) != (&leaving.resume, instance(&leaving)) {
                return Err(busy("the terminal has another conversation now").into());
            }
            state.handover_goes_on(self.pane)?;
            let instance = instance(&now);
            state.handover_begins(self.pane, agent, instance);
            instance.and_then(|instance| state.terminals.take_running(self.pane, instance))
        };
        self.tell(HandoverProgress::Ending);
        let ended = match terminal {
            Some(mut terminal) => terminal.end_whole().map_err(|error| {
                rejected(format!("something in the terminal does not end: {error}")).into()
            }),
            None => Ok(()),
        };
        let handed = ended
            .and_then(|()| self.wait_for_the_conversation(&leaving))
            .and_then(|()| {
                self.commit(|state| {
                    state.handover_goes_on(self.pane)?;
                    Ok(state.put_chat(self.pane, &leaving.resume, directory.clone())?)
                })
            });
        if let Err(stopped) = handed {
            self.go_back(leaving, directory);
            return Err(stopped);
        }
        // After the Layout's event, so that no Client hears of an Agent in a Pane it lacks.
        self.locked().with_chat(self.pane, Chat::wake);
        self.tell(HandoverProgress::Starting);
        self.chat_starts()
    }

    /// Waits for what the terminal's CLI left running to let go of the conversation.
    fn wait_for_the_conversation(&self, leaving: &Leaving) -> Result<(), Stopped> {
        let deadline = Instant::now() + LET_GO;
        let mut told = false;
        while leaving.protocol.still_held(&leaving.resume.session_id) {
            if !std::mem::replace(&mut told, true) {
                self.tell(HandoverProgress::Waiting);
            }
            let again = Instant::now() + ASK_AGAIN;
            while Instant::now() < again {
                self.goes_on()?;
                thread::sleep(LOOK_AGAIN);
            }
            if Instant::now() >= deadline {
                let agent = leaving.resume.kind.label();
                let seconds = LET_GO.as_secs();
                let message =
                    format!("{agent} still has the conversation open after {seconds} seconds");
                return Err(rejected(message).into());
            }
        }
        self.goes_on()
    }

    /// The Pane is a terminal as before, with a shell of its own since the old one ended.
    fn go_back(&self, leaving: Leaving, directory: PathBuf) {
        let resuming = Resuming {
            resume: leaving.resume,
            directory,
            settings: Vec::new(),
        };
        let back = self
            .commit(|state| Ok(state.put_terminal(self.pane, resuming)?))
            .and_then(|()| self.agent_appears());
        if let Err(Stopped::Failed(failure)) = back {
            let pane = self.pane.as_u64();
            tracing::warn!("Pane {pane} is not as it was: {}", failure.message);
        }
    }

    fn chat_starts(&self) -> Result<(), Stopped> {
        loop {
            if self.lifecycle.is_stopping() {
                return Err(stopping().into());
            }
            {
                let mut state = self.locked();
                let chat = state.chats.chat(self.pane);
                match chat.ok_or_else(|| open::no_pane(self.pane))?.phase() {
                    ChatPhase::Starting => {}
                    // It is there, and asks.
                    ChatPhase::Problem(problem)
                        if problem.kind == ChatProblemKind::FolderNotTrusted =>
                    {
                        return Ok(());
                    }
                    ChatPhase::Problem(_) => {
                        let why = state.with_chat(self.pane, Chat::handover_failed);
                        return Err(failed(why.unwrap_or_default()));
                    }
                    ChatPhase::Ready | ChatPhase::Stopped => return Ok(()),
                }
            }
            thread::sleep(LOOK_AGAIN);
        }
    }

    fn to_terminal(&self, end_others: bool) -> Result<(), Stopped> {
        if self.locked().resume_again(self.pane)? {
            self.tell(HandoverProgress::Starting);
            return self.agent_appears();
        }
        let (agent, gives_way) = {
            let state = self.locked();
            let chat = state.chat_in(self.pane)?;
            (chat.agent(), chat.gives_way())
        };
        if gives_way {
            return self.commit(|state| Ok(state.put_shell(self.pane)?));
        }
        launch::installation(&self.state, agent).map_err(Failure::from)?;
        let (resuming, process) = {
            let mut state = self.locked();
            state.handover_goes_on(self.pane)?;
            state.chat_leaves(self.pane, end_others)?
        };
        self.tell(HandoverProgress::Ending);
        let ended = match process {
            Some(process) => process.end().map_err(|error| {
                rejected(format!("the Chat's process does not end: {error}")).into()
            }),
            None => Ok(()),
        };
        let handed = ended.and_then(|()| self.goes_on()).and_then(|()| {
            self.commit(|state| {
                state.handover_goes_on(self.pane)?;
                Ok(state.put_terminal(self.pane, resuming)?)
            })
        });
        if let Err(stopped) = handed {
            self.locked().release_chats(&[self.pane]);
            return Err(stopped);
        }
        self.tell(HandoverProgress::Starting);
        self.agent_appears()
    }

    /// Waits for the Agent whose resume was queued to be there.
    fn agent_appears(&self) -> Result<(), Stopped> {
        let mut since = None;
        loop {
            if self.lifecycle.is_stopping() {
                return Err(stopping().into());
            }
            {
                let state = self.locked();
                if state.session.pane(self.pane).is_none() {
                    return Err(open::no_pane(self.pane).into());
                }
                match (state.agent_lives(self.pane), since) {
                    (true, _) => {
                        let since = *since.get_or_insert_with(Instant::now);
                        let agent = state.agents.get(&self.pane);
                        let reports = agent.is_some_and(|a| a.state != AgentState::Unknown);
                        let marked =
                            !cfg!(windows)
                                || state.terminals.running(self.pane).is_some_and(
                                    |(_, terminal)| terminal.launch_probe().commands_ended().2,
                                );
                        let quiet = if marked { QUIET } else { QUIET_UNMARKED };
                        if reports || since.elapsed() >= quiet {
                            return Ok(());
                        }
                    }
                    (false, Some(_)) => {
                        return Err(failed("the Agent ended at once; its terminal says why"));
                    }
                    (false, None) if !state.resume_reserved(self.pane) => {
                        return Err(failed("the Agent did not start; its terminal says why"));
                    }
                    (false, None) => {}
                }
            }
            thread::sleep(LOOK_AGAIN);
        }
    }
}

impl RuntimeState {
    /// The Agent of a Pane that is handed over, whether or not a side has it now.
    pub(in crate::server) fn handover_agent(&self, pane: PaneId) -> Option<AgentKind> {
        self.chats.handovers.get(&pane)?.agent
    }

    /// What was the instance of the terminal that has ended for the Pane's handover.
    pub(in crate::server) fn handover_terminal(&self, pane: PaneId) -> Option<u64> {
        self.chats.handovers.get(&pane)?.terminal
    }

    fn handover_begins(&mut self, pane: PaneId, agent: AgentKind, terminal: Option<u64>) {
        if let Some(under_way) = self.chats.handovers.get_mut(&pane) {
            under_way.agent = Some(agent);
            under_way.terminal = terminal;
        }
    }

    /// Whether the Pane still has its old side, which must take nothing on any more.
    pub(super) fn leaves_soon(&self, pane: PaneId) -> bool {
        let under_way = self.chats.handovers.get(&pane);
        under_way.is_some_and(|under_way| !under_way.committed)
    }

    fn handover_goes_on(&self, pane: PaneId) -> Result<(), Stopped> {
        match self.chats.handovers.get(&pane) {
            Some(under_way) if under_way.cancelled => Err(Stopped::Cancelled),
            _ if self.session.pane(pane).is_none() => Err(open::no_pane(pane).into()),
            _ => Ok(()),
        }
    }

    /// The Client of the watch `id` cancelled its handover: `Some` with one to end now, since
    /// the Pane has its new side; one that can still go back ends once it has.
    pub(in crate::server) fn cancel_handover(
        &mut self,
        client: u64,
        id: u64,
    ) -> Option<Watch<HandoverProgress>> {
        let mut handovers = self.chats.handovers.values_mut();
        let under_way = handovers.find(|under_way| {
            let watch = under_way.watch.as_ref();
            under_way.client == client && watch.is_some_and(|watch| watch.id() == Some(id))
        })?;
        under_way.cancelled = !under_way.committed;
        under_way.watch.take_if(|_| under_way.committed)
    }

    /// The connection closed: its handovers go on, and nobody hears.
    pub(super) fn forget_handovers_of(&mut self, client: u64) {
        for under_way in self.chats.handovers.values_mut() {
            if under_way.client == client
                && let Some(watch) = under_way.watch.take()
            {
                watch.forget();
            }
        }
    }

    /// The conversation the terminal in `pane` goes on with in a Chat, or why it may not now.
    fn terminal_leaves(&self, pane: PaneId) -> Result<Leaving, Failure> {
        let content = self.session.pane(pane).ok_or_else(|| open::no_pane(pane))?;
        if !content.is_terminal() {
            return Err(open::no_terminal());
        }
        let terminal = self.terminals.running(pane);
        let lives = self.agent_lives(pane);
        let (agent, session) = if lives {
            let info = self.agent_info(pane);
            let info = info.ok_or_else(|| busy("the terminal has just ended"))?;
            let agent = info.agent.kind;
            hands_over(agent)?;
            match info.agent.state {
                AgentState::Unknown => {
                    return Err(busy(format!(
                        "{} does not say whether it is idle; its hooks do",
                        agent.label()
                    )));
                }
                state if !state.at_prompt() => return Err(busy("the Agent is not idle")),
                _ => {}
            }
            let session = info.agent.session_id.ok_or_else(|| {
                Failure::new(
                    kind::NO_CONVERSATION,
                    format!("{} has not said which conversation it has", agent.label()),
                )
            })?;
            (agent, session)
        } else {
            if self.agent_holds(pane) {
                return Err(busy("an Agent is about to start in the Pane"));
            }
            let resume = self
                .kept_conversation(pane)
                .ok_or_else(|| Failure::new(kind::AGENT_NOT_FOUND, "no Agent runs in the Pane"))?;
            hands_over(resume.kind)?;
            (resume.kind, resume.session_id)
        };
        self.not_open(agent, &session, Some(pane))?;
        Ok(Leaving {
            resume: AgentResume {
                kind: agent,
                session_id: session,
            },
            lives,
            terminal: terminal.map(|(instance, terminal)| (instance, terminal.launch_probe())),
            protocol: self
                .chats
                .protocol(agent)
                .ok_or_else(|| open::no_chat(agent))?,
        })
    }

    /// The conversation of a terminal without an Agent: one that did not come up there, or
    /// that a Chat had before.
    fn kept_conversation(&self, pane: PaneId) -> Option<AgentResume> {
        let resume = self.session.pane(pane)?.agent_resume().cloned();
        resume.or_else(|| {
            let chat = &self.chats.parked.get(&pane)?.chat;
            Some(AgentResume {
                kind: chat.agent(),
                session_id: chat.session()?.to_owned(),
            })
        })
    }

    /// Where the Chat works: with its Agent, or where it did before.
    fn chat_directory(
        &self,
        pane: PaneId,
        leaving: &Leaving,
        observed: Option<PathBuf>,
    ) -> PathBuf {
        let parked = self.chats.parked.get(&pane).filter(|parked| {
            !leaving.lives
                && parked.has(
                    leaving.resume.kind,
                    Some(leaving.resume.session_id.as_str()),
                )
        });
        let before = parked.map(|parked| parked.chat.directory().to_owned());
        before
            .or(observed)
            .or_else(|| self.session.pane(pane)?.cwd().map(ToOwned::to_owned))
            .or_else(|| {
                let workspace = self.session.workspace_for_pane(pane)?;
                Some(workspace.root_directory().to_owned())
            })
            .unwrap_or_default()
    }

    /// The Pane's terminal has ended, and its conversation goes on in a Chat.
    fn put_chat(
        &mut self,
        pane: PaneId,
        resume: &AgentResume,
        directory: PathBuf,
    ) -> Result<LayoutEffect, Failure> {
        let session = Some(resume.session_id.clone());
        let parked = self.chats.parked.get(&pane);
        let parked = parked.filter(|parked| parked.has(resume.kind, session.as_deref()));
        let title = parked.and_then(|parked| parked.chat.title());
        let content = ChatContent {
            session_id: session,
            title,
            ..ChatContent::new(resume.kind, directory)
        };
        let name = self.name_to_keep(pane);
        let mut candidate = self.session.clone();
        if !candidate.set_pane_content(pane, PaneContent::Chat(content)) {
            return Err(rejected("no agent CLI gives a conversation that id"));
        }
        let mut effect = commit_layout_candidate(self, candidate, None, None).map_err(rejected)?;
        self.clear_terminal_reports(pane);
        let terminal = self.terminal_pane_closed(pane);
        effect.removed_terminals.extend(terminal);
        self.forget_agent_control(pane);
        self.install_chat(pane, name);
        self.handed_over(pane);
        self.handover_committed(pane);
        Ok(effect)
    }

    /// The Pane's process has ended, a Chat's or a terminal's, and its conversation goes on in
    /// a new shell.
    fn put_terminal(&mut self, pane: PaneId, resuming: Resuming) -> Result<LayoutEffect, Failure> {
        let Resuming {
            resume,
            directory,
            settings,
        } = resuming;
        let name = self.name_to_keep(pane);
        let effect = self.start_new_shell(pane, directory, Some(resume.clone()))?;
        self.forget_agent(pane);
        if self.chats.contains(pane) {
            self.park_chat(pane, name.clone());
            self.handover_committed(pane);
        }
        self.agent_goes_on(pane, resume.kind, name);
        self.handed_over(pane);
        self.queue_resume(pane, resume, settings);
        Ok(effect)
    }

    /// Nothing was said in the Pane's Chat, and a new shell takes its place in its directory.
    fn put_shell(&mut self, pane: PaneId) -> Result<LayoutEffect, Failure> {
        let chat = self.chat_in(pane)?;
        if !chat.gives_way() {
            return Err(busy("the Chat has got a message"));
        }
        let effect = self.start_new_shell(pane, chat.directory().to_owned(), None)?;
        self.chat_pane_closed(pane);
        self.forget_agent(pane);
        self.forget_agent_control(pane);
        Ok(effect)
    }

    fn start_new_shell(
        &mut self,
        pane: PaneId,
        directory: PathBuf,
        agent_resume: Option<AgentResume>,
    ) -> Result<LayoutEffect, Failure> {
        let mut candidate = self.session.clone();
        let content = PaneContent::Terminal {
            cwd: Some(directory),
            agent_resume,
        };
        if !candidate.set_pane_content(pane, content) {
            return Err(open::no_pane(pane));
        }
        let shell = layout::start_shell(self, &candidate, pane).map_err(rejected)?;
        commit_layout_candidate(self, candidate, None, Some(shell)).map_err(rejected)
    }

    /// The name `agent start` gave the Pane's Agent, also once that did not come up.
    fn name_to_keep(&mut self, pane: PaneId) -> Option<String> {
        self.agent_name(pane).or_else(|| {
            let parked = self.chats.parked.get(&pane)?.name.clone();
            parked.filter(|name| self.agent_name_free(name).is_ok())
        })
    }

    fn handover_committed(&mut self, pane: PaneId) {
        if let Some(under_way) = self.chats.handovers.get_mut(&pane) {
            under_way.committed = true;
            under_way.terminal = None;
        }
    }

    /// Holds the Chat in `pane` if it may go on in a terminal, giving how, and the process to
    /// see ended first.
    fn chat_leaves(
        &mut self,
        pane: PaneId,
        end_others: bool,
    ) -> Result<(Resuming, Option<Arc<ChatProcess>>), Failure> {
        let chat = self.chat_in(pane)?;
        let agent = chat.agent();
        hands_over(agent)?;
        let session_id = chat.leaves(end_others)?.to_owned();
        self.not_open(agent, &session_id, Some(pane))?;
        let protocol = self.chats.protocol(agent);
        let protocol = protocol.ok_or_else(|| open::no_chat(agent))?;
        let resuming = Resuming {
            resume: AgentResume {
                kind: agent,
                session_id,
            },
            directory: chat.directory().to_owned(),
            settings: protocol.in_terminal(&chat.settings_in_terminal()),
        };
        self.handover_begins(pane, agent, None);
        let process = self.with_slot(pane, |slot| {
            slot.chat.hold();
            slot.process.clone()
        });
        Ok((resuming, process.ok_or_else(stopping)?))
    }

    /// Types the resume of a conversation that did not come up in the Pane's terminal once
    /// more. `false` when the Pane holds no such terminal.
    fn resume_again(&mut self, pane: PaneId) -> Result<bool, Failure> {
        let content = self.session.pane(pane).ok_or_else(|| open::no_pane(pane))?;
        if !content.is_terminal() || self.agent_holds(pane) {
            return Ok(false);
        }
        let (Some(resume), Some(_)) = (self.kept_conversation(pane), self.terminals.running(pane))
        else {
            return Ok(false);
        };
        let settings = match (
            self.chats.parked.get(&pane),
            self.chats.protocol(resume.kind),
        ) {
            (Some(parked), Some(protocol)) => {
                protocol.in_terminal(&parked.chat.settings_in_terminal())
            }
            _ => Vec::new(),
        };
        let name = self.name_to_keep(pane);
        self.handover_begins(pane, resume.kind, None);
        self.handover_committed(pane);
        self.agent_goes_on(pane, resume.kind, name);
        self.record_agent_resume(pane, Some(resume.clone()));
        self.queue_resume(pane, resume, settings);
        Ok(true)
    }
}
