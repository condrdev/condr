//! Where a Chat, or a past conversation in a terminal, goes (ADR 0115): a Tab of its own, a
//! split, a new Workspace, or the place of an idle shell.

use super::super::*;
use super::chat::fork_title;
use super::{calls, conversations, stopping};
use condr_core::chat::{Origin, Sender};
use condr_core::protocol::{
    AgentStart, ChatFork, ChatOpen, ChatOpened, ChatPlace, ConversationOpen, Failure, kind,
};
use condr_core::{
    AgentKind, AgentResume, ChatContent, ChatInterface, PaneContent, SplitDirection,
    discover_repository, workspace_repositories,
};
use std::path::Path;

/// What opens, and how.
struct Opening {
    place: Place,
    content: PaneContent,
    name: Option<String>,
    /// Who trusts its folder.
    consent: Option<Sender>,
    /// A split takes its Tab's focus.
    focus: bool,
}

enum Place {
    Tab(WorkspaceId),
    Workspace {
        root: PathBuf,
        git: Vec<GitRepository>,
    },
    Beside(PaneId, SplitDirection),
    /// In the place of this Pane's shell, which was idle in this instance of its terminal.
    InsteadOf(PaneId, u64),
}

pub(super) fn no_chat(agent: AgentKind) -> Failure {
    let why = match &agent.spec().chat {
        ChatInterface::None(why) => *why,
        ChatInterface::Protocol(_) => "this Server has none for it",
    };
    let message = format!("{} has no Chat: {why}", agent.label());
    Failure::new(kind::CHAT_UNSUPPORTED, message)
}

fn missing(folder: &Path) -> Failure {
    let message = format!("the folder is gone: {}", folder.display());
    Failure::new(kind::FOLDER_MISSING, message)
}

/// Refuses `folder`'s conversation another directory where the Agent would show that one and work
/// in its own all the same, which it makes again when it is gone.
fn can_go_on(agent: AgentKind, folder: &Path, directory: &Path) -> Result<(), Failure> {
    let keeps = agent
        .chat()
        .is_some_and(|chat| chat.protocol.keeps_folder());
    if !keeps || folder == directory {
        return Ok(());
    }
    let message = format!(
        "{} goes on with a conversation only in the folder it began in: {}",
        agent.label(),
        folder.display()
    );
    Err(Failure::new(kind::FOLDER_MISSING, message))
}

pub(super) fn chat(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    request: ChatOpen,
) -> Result<ChatOpened, Failure> {
    let ChatOpen {
        place,
        agent,
        directory,
        conversation,
        here,
        trust_folder,
        name,
        by,
    } = request;
    {
        let mut state = state.lock().or_abort();
        if let Some(name) = &name {
            state.agent_name_free(name)?;
        }
        if state.chats.protocol(agent).is_none() {
            return Err(no_chat(agent));
        }
    }
    launch::installation(state, agent)?;
    let mut directory = match directory {
        Some(directory) => directory,
        None => directory_of(state, place)?,
    };
    if let Some(session) = &conversation {
        let past = conversations::find(state, agent, session)?;
        if here {
            can_go_on(agent, &past.folder, &directory)?;
        } else {
            directory = past.folder;
        }
    }
    if !directory.is_dir() {
        return Err(missing(&directory));
    }
    let place = match place {
        ChatPlace::NewTab(workspace) => Place::Tab(workspace),
        ChatPlace::Beside { pane, direction } => Place::Beside(pane, direction),
        ChatPlace::InsteadOf(pane) => Place::InsteadOf(pane, idle_shell(state, pane, false)?),
    };
    let content = ChatContent {
        session_id: conversation,
        ..ChatContent::new(agent, directory)
    };
    let opening = Opening {
        place,
        content: PaneContent::Chat(content),
        name,
        consent: trust_folder.then(|| state.lock().or_abort().chat_sender(by)),
        focus: by.origin != Origin::Cli,
    };
    open(state, lifecycle, opening)
}

pub(super) fn conversation(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    request: ConversationOpen,
) -> Result<ChatOpened, Failure> {
    let ConversationOpen {
        agent,
        session_id,
        folder,
        workspace,
        in_terminal,
        here,
    } = request;
    let shown = || {
        let state = state.lock().or_abort();
        let pane = state.conversation_pane(agent, &session_id, None)?;
        state.opened(pane, true)
    };
    if let Some(opened) = shown() {
        return Ok(opened);
    }
    if !in_terminal && state.lock().or_abort().chats.protocol(agent).is_none() {
        return Err(no_chat(agent));
    }
    launch::installation(state, agent)?;
    let (directory, place) = if here {
        let workspace = workspace.ok_or_else(|| {
            Failure::new(
                kind::WORKSPACE_NOT_FOUND,
                "no Workspace to go on in was named",
            )
        })?;
        let root = request::workspace_root(state, workspace).map_err(request::unknown_workspace)?;
        if !in_terminal {
            can_go_on(agent, &folder, &root)?;
        }
        (root, Place::Tab(workspace))
    } else if folder.is_dir() {
        let place = home(state, &folder, workspace);
        (folder, place)
    } else {
        return Err(missing(&folder));
    };
    let content = if in_terminal {
        PaneContent::Terminal {
            cwd: Some(directory),
            agent_resume: Some(AgentResume {
                kind: agent,
                session_id: session_id.clone(),
            }),
        }
    } else {
        PaneContent::Chat(ChatContent {
            session_id: Some(session_id.clone()),
            ..ChatContent::new(agent, directory)
        })
    };
    let opening = Opening {
        place,
        content,
        name: None,
        consent: None,
        focus: true,
    };
    match open(state, lifecycle, opening) {
        // Someone else opened it just now.
        Err(failure) if failure.is(kind::CONVERSATION_OPEN) => shown().ok_or(failure),
        opened => opened,
    }
}

/// Another conversation that begins as the one in the Pane, in a Tab of its own.
pub(super) fn fork(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    request: ChatFork,
) -> Result<ChatOpened, Failure> {
    let ChatFork { pane, turn, by } = request;
    let (workspace, content) = {
        let state = calls::once_read(state, pane)?;
        let mut content = state.chat_in(pane)?.forked(turn.as_ref())?;
        let titles = || {
            state
                .chats
                .slots
                .values()
                .filter_map(|slot| slot.chat.title())
        };
        let taken = |title: &str| titles().any(|it| it == title);
        content.title = content.title.map(|title| fork_title(&title, taken));
        let workspace = state.session.workspace_for_pane(pane);
        (workspace.ok_or_else(|| no_pane(pane))?.id(), content)
    };
    if !content.directory.is_dir() {
        return Err(missing(&content.directory));
    }
    let opening = Opening {
        place: Place::Tab(workspace),
        content: PaneContent::Chat(content),
        name: None,
        consent: None,
        focus: by.origin != Origin::Cli,
    };
    open(state, lifecycle, opening)
}

/// The Workspace of a conversation that started in `folder`: the one on screen when that
/// holds it, else the one that does most closely, else a new one.
fn home(state: &Mutex<RuntimeState>, folder: &Path, shown: Option<WorkspaceId>) -> Place {
    let mut workspaces: Vec<(WorkspaceId, PathBuf)> = {
        let state = state.lock().or_abort();
        let workspaces = state.session.workspaces().iter();
        let workspaces = workspaces.map(|w| (w.id(), w.root_directory().to_owned()));
        workspaces.collect()
    };
    workspaces.retain(|(_, root)| conversations::holds(root, folder));
    let closest = workspaces
        .iter()
        .max_by_key(|(id, root)| (Some(*id) == shown, root.components().count()));
    if let Some((workspace, _)) = closest {
        return Place::Tab(*workspace);
    }
    let root = match discover_repository(folder) {
        Ok(Some(repository)) => repository.root().to_owned(),
        _ => folder.to_owned(),
    };
    Place::Workspace {
        git: workspace_repositories(&root).unwrap_or_default(),
        root,
    }
}

/// Where a Chat works that was not told: with the Pane it is opened at, else in the
/// Workspace's Root Directory.
fn directory_of(state: &Mutex<RuntimeState>, place: ChatPlace) -> Result<PathBuf, Failure> {
    let pane = match place {
        ChatPlace::NewTab(workspace) => {
            return request::workspace_root(state, workspace).map_err(request::unknown_workspace);
        }
        ChatPlace::Beside { pane, .. } | ChatPlace::InsteadOf(pane) => pane,
    };
    let probe = state.lock().or_abort().terminal_cwd_probe(pane);
    let observed = observe_terminal_cwds(probe.into_iter().collect());
    let mut state = state.lock().or_abort();
    state.record_terminal_cwd_observations(observed);
    let workspace = state.session.workspace_for_pane(pane);
    let root = workspace.ok_or_else(|| no_pane(pane))?.root_directory();
    let directory = state.session.pane(pane).and_then(|pane| pane.cwd());
    Ok(directory.unwrap_or(root).to_owned())
}

pub(super) fn no_pane(pane: PaneId) -> Failure {
    Failure::new(kind::PANE_NOT_FOUND, format!("no Pane {}", pane.as_u64()))
}

pub(super) fn no_terminal() -> Failure {
    Failure::new(kind::PANE_NOT_TERMINAL, "the Pane holds no terminal")
}

fn busy(why: &str) -> Failure {
    Failure::new(kind::PANE_BUSY, why)
}

/// Puts a Chat in the place of a shell Condr opened for the Agent, in its Workspace's Root
/// Directory. One `used`, by a worktree's setup, has to be back at its prompt.
pub(in crate::server) fn instead_of_shell(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    pane: PaneId,
    agent: AgentKind,
    used: bool,
) -> Result<(), Failure> {
    launch::installation(state, agent)?;
    let instance = if used {
        idle_shell(state, pane, true)?
    } else {
        state.lock().or_abort().running_shell(pane)?.0
    };
    let directory = {
        let state = state.lock().or_abort();
        let workspace = state.session.workspace_for_pane(pane);
        let workspace = workspace.ok_or_else(|| no_pane(pane))?;
        workspace.root_directory().to_owned()
    };
    let opening = Opening {
        place: Place::InsteadOf(pane, instance),
        content: PaneContent::Chat(ChatContent::new(agent, directory)),
        name: None,
        consent: None,
        focus: false,
    };
    open(state, lifecycle, opening).map(|_| ())
}

/// Readies the Pane's shell for an Agent to go on with a past conversation, and gives the
/// arguments that do. Unless it goes on `here`, the shell is one in the conversation's own
/// folder: another takes its place when it is elsewhere.
pub(in crate::server) fn resume_in_shell(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    start: &AgentStart,
) -> Result<Vec<String>, Failure> {
    let (pane, agent) = (start.pane_id, start.kind);
    let resume = AgentResume {
        kind: agent,
        session_id: start.conversation.clone().unwrap_or_default(),
    };
    let args = resume.args();
    if args.is_empty() {
        let message = format!("{} resumes no conversation", agent.label());
        return Err(Failure::new(kind::AGENT_UNSUPPORTED, message));
    }
    let recorded = {
        let mut state = state.lock().or_abort();
        state.agent_name_free(&start.name)?;
        state.takes_agent(pane)?;
        state.not_open(agent, &resume.session_id, None)?;
        state.chats.protocol(agent).is_some()
    };
    // Only a Chat's protocol tells where one started, or that there is none.
    if !recorded {
        return Ok(args);
    }
    let folder = conversations::find(state, agent, &resume.session_id)?.folder;
    if start.here {
        return Ok(args);
    }
    if !folder.is_dir() {
        return Err(missing(&folder));
    }
    let real = |path: &Path| condr_core::real_path(path).ok();
    if real(&directory_of(state, ChatPlace::InsteadOf(pane))?) != real(&folder) {
        let opening = Opening {
            place: Place::InsteadOf(pane, idle_shell(state, pane, false)?),
            content: PaneContent::Terminal {
                cwd: Some(folder),
                agent_resume: None,
            },
            name: None,
            consent: None,
            focus: false,
        };
        open(state, lifecycle, opening)?;
    }
    Ok(args)
}

/// Waits for the Pane's shell to be at its prompt, and gives its terminal's instance. What it
/// runs is waited for too when it `ends` soon, a prompt's own hook after a setup, or may be
/// its startup files'.
fn idle_shell(state: &Mutex<RuntimeState>, pane: PaneId, ends: bool) -> Result<u64, Failure> {
    let deadline = Instant::now() + launch::SHELL_READY_TIMEOUT;
    loop {
        let (instance, probe) = state.lock().or_abort().running_shell(pane)?;
        match probe.readiness() {
            ShellReadiness::Ready(_) => return Ok(instance),
            ShellReadiness::Busy
                if (ends || probe.may_be_starting()) && Instant::now() < deadline =>
            {
                thread::sleep(PROMPT_POLL_INTERVAL);
            }
            ShellReadiness::Busy => return Err(busy("the Pane's shell runs something")),
            ShellReadiness::Starting if Instant::now() < deadline => {
                thread::sleep(PROMPT_POLL_INTERVAL);
            }
            ShellReadiness::Starting => return Err(busy("the Pane's shell is not ready yet")),
        }
    }
}

fn open(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    opening: Opening,
) -> Result<ChatOpened, Failure> {
    let consent = opening.consent.clone();
    let mut refused = None;
    let committed = Layouts::own(state, lifecycle).commit(|state| {
        state.put_opening(opening).map_err(|failure| {
            let reason = failure.message.clone();
            refused = Some(failure);
            reason
        })
    });
    let pane = match committed {
        Ok(LayoutResult::PaneCreated { pane_id }) => pane_id,
        Ok(_) => unreachable!("`put_opening` says which Pane"),
        Err(_) if refused.is_some() => return Err(refused.expect("just seen")),
        Err(_) if lifecycle.is_stopping() => return Err(stopping()),
        Err(reason) => return Err(Failure::new(kind::REJECTED, reason)),
    };
    let mut state = state.lock().or_abort();
    // After the Layout's event, so that no Client hears of an Agent in a Pane it lacks.
    state.with_chat(pane, |chat| match consent {
        Some(by) => chat.open_trusted(by),
        None => chat.wake(),
    });
    state.opened(pane, false).ok_or_else(|| no_pane(pane))
}

impl RuntimeState {
    fn opened(&self, pane: PaneId, already_open: bool) -> Option<ChatOpened> {
        Some(ChatOpened {
            workspace: self.session.workspace_for_pane(pane)?.id(),
            tab: self.session.tab_for_pane(pane)?.id(),
            pane,
            already_open,
        })
    }

    /// Refuses a conversation some Pane has, besides `except`, and says which.
    pub(super) fn not_open(
        &self,
        agent: AgentKind,
        session: &str,
        except: Option<PaneId>,
    ) -> Result<(), Failure> {
        let Some(pane) = self.conversation_pane(agent, session, except) else {
            return Ok(());
        };
        let message = format!("the conversation is open in Pane {}", pane.as_u64());
        let failure = Failure::new(kind::CONVERSATION_OPEN, message);
        Err(failure.with_detail("pane", pane.as_u64().to_string()))
    }

    /// The Pane's terminal, which an Agent may take.
    fn running_shell(
        &mut self,
        pane: PaneId,
    ) -> Result<(u64, condr_core::TerminalLaunchProbe), Failure> {
        self.takes_agent(pane)?;
        let running = self.terminals.running(pane);
        let (instance, terminal) = running.ok_or_else(|| {
            let message = format!("Pane {} has no live Terminal", pane.as_u64());
            Failure::new(kind::PANE_NOT_RUNNING, message)
        })?;
        Ok((instance, terminal.launch_probe()))
    }

    /// Whether an Agent may take the Pane's shell now.
    fn takes_agent(&mut self, pane: PaneId) -> Result<(), Failure> {
        match self.session.pane(pane) {
            None => return Err(no_pane(pane)),
            Some(pane) if !pane.is_terminal() => return Err(no_terminal()),
            Some(_) => {}
        }
        self.setup_allows_agent(pane)?;
        if self.agent_holds(pane) {
            return Err(busy("the Pane has an Agent, or one about to start"));
        }
        Ok(())
    }

    fn put_opening(&mut self, opening: Opening) -> Result<LayoutEffect, Failure> {
        let Opening {
            place,
            content,
            name,
            consent: _,
            focus,
        } = opening;
        let conversation = match &content {
            PaneContent::Chat(chat) => (chat.session_id.as_deref()).map(|id| (chat.agent, id)),
            PaneContent::Terminal { agent_resume, .. } => {
                (agent_resume.as_ref()).map(|resume| (resume.kind, resume.session_id.as_str()))
            }
            _ => None,
        };
        if let Some((agent, session)) = conversation {
            self.not_open(agent, session, None)?;
        }
        if let Some(name) = &name {
            self.agent_name_free(name)?;
        }

        let full = || Failure::new(kind::REJECTED, "the Session has no room for another Pane");
        let mut candidate = self.session.clone();
        let mut replaces = false;
        let pane = match &place {
            Place::Tab(workspace) => {
                request::checked_workspace(self, *workspace).map_err(request::unknown_workspace)?;
                let tab = candidate.create_tab(*workspace, None).ok_or_else(full)?;
                candidate.tab(tab).and_then(|tab| tab.focused_pane())
            }
            Place::Workspace { root, .. } => {
                let workspace = candidate.create_workspace(root.clone()).ok_or_else(full)?;
                candidate
                    .workspace(workspace)
                    .and_then(|w| w.tabs()[0].focused_pane())
            }
            Place::Beside(pane, direction) => {
                candidate.pane(*pane).ok_or_else(|| no_pane(*pane))?;
                let pane = candidate
                    .split_pane(*pane, *direction, 0.5)
                    .ok_or_else(full)?;
                if !focus {
                    candidate.preserve_focus_from(&self.session);
                }
                candidate.pane(pane)
            }
            Place::InsteadOf(pane, instance) => {
                self.takes_agent(*pane)?;
                if !self.terminal_is_current(*pane, *instance) {
                    return Err(busy("the Pane's terminal was replaced"));
                }
                replaces = true;
                candidate.pane(*pane)
            }
        };
        let pane = pane.expect("just made or found").id();
        let is_chat = matches!(content, PaneContent::Chat(_));
        if !candidate.set_pane_content(pane, content) {
            return Err(Failure::new(
                kind::CONVERSATION_NOT_FOUND,
                "no agent CLI gives a conversation that id",
            ));
        }
        let rejected = |reason| Failure::new(kind::REJECTED, reason);
        let shell = (!is_chat).then(|| layout::start_shell(self, &candidate, pane));
        let shell = shell.transpose().map_err(rejected)?;
        let mut replaced = None;
        if replaces {
            // The commit cannot fail after this, with the terminal gone.
            validate_persistable_snapshot(&candidate.snapshot()).map_err(rejected)?;
            self.clear_terminal_reports(pane);
            replaced = self.terminal_pane_closed(pane);
            self.agent_pane_closed(pane);
        }
        let mut effect = commit_layout_candidate(self, candidate, None, shell).map_err(rejected)?;
        effect.removed_terminals.extend(replaced);
        if let Place::Workspace { git, .. } = place {
            let workspace = self.session.workspace_for_pane(pane).expect("just made");
            set_workspace_git(self, workspace.id(), git);
        }
        if is_chat {
            self.install_chat(pane, name);
        } else {
            self.queue_agent_resume(pane);
        }
        effect.result = LayoutResult::PaneCreated { pane_id: pane };
        Ok(effect)
    }
}
