//! Chats (ADR 0115) with a real process that is a script, and an adapter of the tests' own:
//! what waits for hours, and what another Pane does. `tests/chats.rs` has the ones a real
//! Claude Code's protocol goes through.

use super::launch::Fixture;
use super::*;
use crate::server::chats::adapter::{Event, RecordRead};
use crate::server::chats::fake::Fake;
use condr_core::agent_discovery::AgentInstallation;
use condr_core::chat::{
    ChatPhase, ChatProblemKind, ChatState, EntryContent, EntryId, MessageId, MessagePart, Origin,
    RequestAnswer, RequestContent, RequestKind, SenderKind, TurnId, TurnOutcome, plain_text,
};
use condr_core::protocol::{
    AgentRequest, AgentStart, Answer, Call, Caller, ChatActor, ChatAnswer, ChatFork,
    ChatMessageRef, ChatOpen, ChatPlace, ChatRead, ChatRequest, ChatRequestPartQuery,
    ChatRequestQuery, ChatSend, ChatWait, ChatWaited, ChatWatch, ConversationQuery, Failure,
    Handover, HandoverProgress, PastConversation, Request, TaskCreate, TaskRequest, TaskResponse,
    TaskStart, TaskStarted, TeamRunRequest, decode_chat_request, kind,
};
use condr_core::{
    AgentKind, AgentResume, AgentState, MemberRecord, ProcessIdentity, RunAction, RunTarget,
    SplitDirection, StartPlace, TaskId, TeamRunId, TeamRunRecord, WorktreeSetup,
};
use std::path::Path;

const SESSION: &str = "11111111-2222-4333-8444-555555555555";

/// One Call to `ChatService` and its method's own response.
macro_rules! call {
    ($client:expr, $method:ident($request:expr)) => {
        match $client.call(ChatRequest::$method($request)).unwrap() {
            Answer::$method { outcome, .. } => outcome,
            other => panic!("{other:?}"),
        }
    };
}

struct Chats {
    fixture: Fixture,
    fake: &'static Fake,
    client: ClientConnection,
    workspace: WorkspaceId,
}

impl Chats {
    fn new(name: &str) -> Self {
        Self::with(Fixture::new(name))
    }

    fn with(fixture: Fixture) -> Self {
        std::fs::create_dir_all(&fixture.root).unwrap();
        let script = fixture.root.join("agent");
        // It answers every message at once, but one that says `stay` never and one that says
        // `hold` once there is a file `go`, and says what the file `say` has to one that asks
        // for it. One that says `serve` leaves something running after its Turn. With a file
        // `deaf` it does not shake hands.
        let text = r#"#!/bin/sh
echo $$ >> '{root}/pids'
echo "$PWD $*" >> '{root}/runs'
while IFS= read -r line; do
  printf '%s\n' "$line" >> '{root}/got'
  id=${line#*'"id":"'}; id=${id%%'"'*}
  case "$line" in
    *'"type":"hello"'*)
      [ -e '{root}/deaf' ] && continue
      echo '{"type":"session","id":"{session}"}'
      echo '{"type":"ready"}' ;;
    *'"type":"message"'*)
      echo '{"type":"started","turn":"t-'$id'","message":"'$id'"}'
      case "$line" in
        *'"text":"stay"'*) continue ;;
        *'"text":"hold"'*) until [ -e '{root}/go' ]; do sleep 0.05; done ;;
        *'"text":"say"'*) cat '{root}/say'; continue ;;
        *'"text":"serve"'*) echo '{"type":"background","tasks":["npm run dev"]}' ;;
      esac
      echo '{"type":"says","id":"a-'$id'","turn":"t-'$id'","text":"done"}'
      echo '{"type":"ended","turn":"t-'$id'"}' ;;
  esac
done
"#;
        let text = text
            .replace("{root}", fixture.root.to_str().unwrap())
            .replace("{session}", SESSION);
        std::fs::write(&script, text).unwrap();
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        fixture.agents(vec![AgentInstallation {
            kind: AgentKind::Claude,
            executable: script,
        }]);
        let fake = Fake::leak();
        fixture.handle.state.lock().unwrap().chats.fake = Some(fake);
        let mut client = fixture.connect();
        let folder = fixture.root.join("work");
        std::fs::create_dir_all(&folder).unwrap();
        let workspace = fixture.workspace(&mut client, &folder);
        Self {
            fixture,
            fake,
            client,
            workspace,
        }
    }

    fn try_open(&mut self, place: ChatPlace) -> Result<PaneId, Failure> {
        let open = ChatOpen::new(place, AgentKind::Claude, me());
        call!(self.client, OpenChat(open)).map(|opened| opened.pane)
    }

    fn open(&mut self) -> PaneId {
        self.try_open(ChatPlace::NewTab(self.workspace)).unwrap()
    }

    fn say(&mut self, pane: PaneId, text: &str) -> MessageId {
        let id = MessageId::from_uuid(uuid::Uuid::new_v4());
        let send = ChatSend {
            pane,
            id,
            parts: vec![MessagePart::Text(text.into())],
            steer: false,
            by: me(),
            replaces: None,
            end_others: false,
        };
        call!(self.client, SendChatMessage(send)).unwrap();
        id
    }

    fn wait(&mut self, pane: PaneId, id: MessageId) -> ChatWaited {
        let wait = ChatWait {
            pane,
            id,
            timeout_ms: 20_000,
            caller: None,
        };
        call!(self.client, WaitForChatMessage(wait)).unwrap()
    }

    fn outcome(&mut self, pane: PaneId, id: MessageId) -> TurnOutcome {
        match self.wait(pane, id) {
            ChatWaited::Ended { turn, .. } => turn.outcome,
            other => panic!("{other:?}"),
        }
    }

    /// What a Client that opens the Chat now is shown, which starts it.
    fn shown(&self, pane: PaneId) -> ChatState {
        let mut client = self.fixture.connect();
        let request: Request = ChatRequest::WatchChat(ChatWatch {
            pane,
            position: None,
        })
        .into();
        let Answer::WatchChat {
            outcome: Ok(update),
            ..
        } = client.call(request).unwrap()
        else {
            panic!("the Chat");
        };
        *update.state.expect("the first update has it all")
    }

    fn until_phase(&self, pane: PaneId, wanted: impl Fn(&ChatPhase) -> bool) {
        until(|| wanted(&self.shown(pane).phase));
    }

    /// The machine is awake for so long.
    fn after(&self, seconds: u64) {
        let mut state = self.fixture.handle.state.lock().unwrap();
        state.skip_chat_time(Duration::from_secs(seconds));
    }

    fn lines(&self, file: &str) -> Vec<String> {
        let text = std::fs::read_to_string(self.fixture.root.join(file)).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    /// The process that started last.
    fn process(&self) -> ProcessIdentity {
        until(|| !self.lines("pids").is_empty());
        let pid = self.lines("pids").pop().unwrap().parse().unwrap();
        ProcessIdentity::of(pid).expect("it runs")
    }

    fn agent_state(&self, pane: PaneId) -> AgentState {
        let info = self.fixture.handle.state.lock().unwrap().agent_info(pane);
        info.expect("its Agent").agent.state
    }

    /// A worktree of `parent` on a branch of its own, for a Chat: its first Pane.
    fn worktree(&mut self, parent: WorkspaceId, branch: &str) -> PaneId {
        let create = LayoutCommand::CreateWorktree {
            parent_workspace_id: parent,
            branch: branch.into(),
            start: None,
            setup: WorktreeSetup::Run(None),
            folder: None,
            copy_include: false,
            chat: Some(AgentKind::Claude),
        };
        match self.client.layout(create).unwrap().unwrap() {
            LayoutResult::WorkspaceCreated { pane_id, .. } => pane_id,
            other => panic!("{other:?}"),
        }
    }

    fn try_start(&mut self, start: TaskStart) -> Result<TaskStarted, Failure> {
        match self.client.task(TaskRequest::StartTask(start)).unwrap()? {
            TaskResponse::StartTask(started) => Ok(started),
            other => panic!("{other:?}"),
        }
    }

    fn task(&mut self, title: &str, repository: Option<&Path>) -> TaskId {
        let create = TaskCreate {
            title: title.into(),
            description: "It grows.\nFor ever.".into(),
            repository: repository.map(Path::to_path_buf),
        };
        match self.client.task(TaskRequest::CreateTask(create)).unwrap() {
            Ok(TaskResponse::CreateTask(task)) => task.id,
            other => panic!("{other:?}"),
        }
    }

    /// A new Tab's.
    fn shell(&mut self) -> PaneId {
        let tab = LayoutCommand::CreateTab {
            workspace_id: self.workspace,
            name: None,
            cwd_from: None,
        };
        match self.client.layout(tab).unwrap().unwrap() {
            LayoutResult::TabCreated { pane_id, .. } => pane_id,
            other => panic!("{other:?}"),
        }
    }

    fn is_chat(&self, pane: PaneId) -> bool {
        let state = self.fixture.handle.state.lock().unwrap();
        state.chats.contains(pane)
    }

    fn close(&mut self, pane: PaneId) {
        let close = LayoutCommand::ClosePane { pane_id: pane };
        self.client.layout(close).unwrap().unwrap();
    }
}

fn past(id: &str, folder: impl Into<PathBuf>) -> PastConversation {
    PastConversation {
        agent: AgentKind::Claude,
        session_id: id.into(),
        title: String::new(),
        folder: folder.into(),
        folder_missing: false,
        branch: Some("main".into()),
        updated_at: 1,
        pane: None,
    }
}

fn me() -> Caller {
    Caller::app(Origin::Desktop)
}

fn until(ready: impl Fn() -> bool) {
    for _ in 0..1000 {
        if ready() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("it never got there");
}

fn is_gone(process: ProcessIdentity) -> bool {
    ProcessIdentity::of(process.pid) != Some(process)
}

fn problem(phase: &ChatPhase, kind: ChatProblemKind) -> bool {
    matches!(phase, ChatPhase::Problem(problem) if problem.kind == kind)
}

#[test]
fn a_cli_that_never_shakes_hands_is_ended_once_the_machine_was_awake_for_long_enough() {
    let mut chats = Chats::new("chat-deaf");
    let deaf = chats.fixture.root.join("deaf");
    std::fs::write(&deaf, "").unwrap();
    let pane = chats.open();
    let process = chats.process();
    let id = chats.say(pane, "hello");
    // Asleep for hours, which is no time at all.
    {
        let mut state = chats.fixture.handle.state.lock().unwrap();
        state.tick_chats(Instant::now() + Duration::from_secs(9000));
    }
    assert_eq!(chats.shown(pane).phase, ChatPhase::Starting);
    chats.after(30);
    chats.until_phase(pane, |phase| problem(phase, ChatProblemKind::StartFailed));
    until(|| is_gone(process));
    assert_eq!(chats.agent_state(pane), AgentState::Error);

    std::fs::remove_file(deaf).unwrap();
    let actor = ChatActor { pane, by: me() };
    call!(chats.client, ContinueChat(actor)).unwrap();
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
}

#[test]
fn an_idle_process_ends_after_three_hours_and_the_next_message_starts_it_again() {
    let mut chats = Chats::new("chat-idle");
    let pane = chats.open();
    let id = chats.say(pane, "hello");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
    let process = chats.process();
    chats.after(3 * 3600 - 100);
    thread::sleep(Duration::from_millis(1500));
    assert!(!is_gone(process));
    chats.after(200);
    until(|| is_gone(process));
    assert_eq!(chats.agent_state(pane), AgentState::Done, "nothing changed");
    assert_eq!(chats.lines("pids").len(), 1);

    let id = chats.say(pane, "again");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
    let mut hello = chats.lines("got").into_iter();
    let hello = hello.rfind(|line| line.contains("hello")).unwrap();
    assert!(
        hello.contains(&format!(r#""resume":"{SESSION}""#)),
        "{hello}"
    );
}

#[test]
fn a_chat_someone_just_looked_at_is_not_idle() {
    let mut chats = Chats::new("chat-idle-looked-at");
    let pane = chats.open();
    let id = chats.say(pane, "hello");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
    let process = chats.process();
    chats.after(3 * 3600 - 100);
    assert_eq!(chats.shown(pane).phase, ChatPhase::Ready);
    chats.after(200);
    thread::sleep(Duration::from_millis(2500));
    assert!(!is_gone(process));
}

#[test]
fn how_long_an_agent_may_be_idle_is_a_setting_that_applies_at_once() {
    let mut chats = Chats::new("chat-idle-setting");
    let set = |chats: &Chats, minutes| {
        let mut state = chats.fixture.handle.state.lock().unwrap();
        state.settings.chat_idle_minutes = Some(minutes);
    };
    set(&chats, 0);
    let (pane, _) = talked(&mut chats);
    let process = chats.process();
    chats.after(30 * 24 * 3600);
    thread::sleep(Duration::from_millis(2500));
    assert!(!is_gone(process), "0 is for ever");
    set(&chats, 180);
    until(|| is_gone(process));
    assert_eq!(chats.agent_state(pane), AgentState::Done);
}

#[test]
fn an_interrupt_not_obeyed_ends_the_process() {
    let mut chats = Chats::new("chat-stubborn");
    let pane = chats.open();
    let id = chats.say(pane, "stay");
    // Its Agent's state is Working before the message has gone, which an interrupt then keeps.
    until(|| chats.shown(pane).working);
    let began = Event::TurnStarted {
        id: TurnId::new("t1"),
        message: Some(id),
        at: None,
    };
    chats.fake.disk.lock().unwrap().record.0.push(began);
    let process = chats.process();
    call!(chats.client, InterruptChat(ChatActor { pane, by: me() })).unwrap();
    let next = chats.say(pane, "next");
    let paused = ChatMessageRef { pane, id: next };
    call!(chats.client, TakeBackChatMessage(paused)).unwrap();
    chats.after(10);
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Interrupted);
    until(|| is_gone(process));
    assert_eq!(chats.agent_state(pane), AgentState::Idle);
}

#[test]
fn a_chat_gives_way_to_a_terminal_with_its_conversation_until_that_leaves() {
    let mut chats = Chats::new("chat-gives-way");
    let pane = chats.open();
    let id = chats.say(pane, "hello");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
    let process = chats.process();
    let split = LayoutCommand::SplitPane {
        pane_id: pane,
        direction: SplitDirection::Horizontal,
        focus: true,
    };
    let LayoutResult::PaneCreated { pane_id: terminal } =
        chats.client.layout(split).unwrap().unwrap()
    else {
        panic!("a terminal");
    };
    let resume = AgentResume {
        kind: AgentKind::Claude,
        session_id: SESSION.into(),
    };
    {
        let mut state = chats.fixture.handle.state.lock().unwrap();
        state.record_agent_resume(terminal, Some(resume));
    }
    until(|| is_gone(process));
    chats.until_phase(pane, |phase| {
        matches!(phase, ChatPhase::Problem(problem)
            if problem.kind == ChatProblemKind::HeldElsewhere && problem.pane == Some(terminal))
    });
    let id = chats.say(pane, "meanwhile");
    assert_eq!(chats.lines("pids").len(), 1);

    let reads = chats.fake.disk.lock().unwrap().reads;
    chats.close(terminal);
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
    let disk = chats.fake.disk.lock().unwrap();
    assert!(disk.reads > reads, "what was said there is read");
}

#[test]
fn a_conversation_someone_outside_condr_has_starts_nothing() {
    let mut chats = Chats::new("chat-held");
    let pane = chats.open();
    let id = chats.say(pane, "hello");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
    chats.fake.disk.lock().unwrap().holder = Some(4242);
    let process = chats.process();
    chats.after(3 * 3600);
    until(|| is_gone(process));
    let id = chats.say(pane, "again");
    chats.until_phase(pane, |phase| problem(phase, ChatProblemKind::HeldElsewhere));
    assert_eq!(chats.lines("pids").len(), 1);
    chats.fake.disk.lock().unwrap().holder = None;
    call!(chats.client, ContinueChat(ChatActor { pane, by: me() })).unwrap();
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
}

#[test]
fn a_chat_takes_the_place_of_an_idle_shell_alone() {
    let mut chats = Chats::new("chat-instead");
    let session = chats.fixture.session();
    let workspace = session.workspace(chats.workspace).unwrap();
    let pane = workspace.tabs()[0].focused_pane().unwrap().id();
    let busy = TerminalCommand::Text("cat\r".into());
    until(|| {
        let state = chats.fixture.handle.state.lock().unwrap();
        let (_, terminal) = state.terminals.running(pane).unwrap();
        matches!(
            terminal.launch_probe().readiness(),
            ShellReadiness::Ready(_)
        )
    });
    chats.client.send_input(pane, vec![busy]).unwrap().unwrap();
    until(|| {
        let state = chats.fixture.handle.state.lock().unwrap();
        let (_, terminal) = state.terminals.running(pane).unwrap();
        matches!(terminal.launch_probe().readiness(), ShellReadiness::Busy)
    });
    let refused = chats.try_open(ChatPlace::InsteadOf(pane)).unwrap_err();
    assert!(refused.is(kind::PANE_BUSY), "{refused:?}");
    let stop = TerminalCommand::Text("\u{4}".into());
    chats.client.send_input(pane, vec![stop]).unwrap().unwrap();
    until(|| {
        let state = chats.fixture.handle.state.lock().unwrap();
        let (_, terminal) = state.terminals.running(pane).unwrap();
        matches!(
            terminal.launch_probe().readiness(),
            ShellReadiness::Ready(_)
        )
    });
    assert_eq!(chats.try_open(ChatPlace::InsteadOf(pane)).unwrap(), pane);
    let id = chats.say(pane, "hello");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
    let state = chats.fixture.handle.state.lock().unwrap();
    assert!(state.terminals.running(pane).is_none());
}

/// The first Pane of a new Workspace, whose shell has no integration to say that it is
/// through with its startup files.
#[test]
fn a_chat_waits_for_what_a_new_shell_begins_with() {
    let mut chats = Chats::new("chat-startup");
    {
        let mut state = chats.fixture.handle.state.lock().unwrap();
        state.settings.shell_integration = false;
    }
    let pane = chats.shell();
    let startup = TerminalCommand::Text("sleep 1\r".into());
    chats
        .client
        .send_input(pane, vec![startup])
        .unwrap()
        .unwrap();
    until(|| {
        let state = chats.fixture.handle.state.lock().unwrap();
        let (_, terminal) = state.terminals.running(pane).unwrap();
        matches!(terminal.launch_probe().readiness(), ShellReadiness::Busy)
    });
    assert_eq!(chats.try_open(ChatPlace::InsteadOf(pane)).unwrap(), pane);
}

/// The CLI could give it again only by a second process on the conversation.
#[test]
fn an_image_the_process_told_is_not_asked_for_again() {
    let mut chats = Chats::new("chat-image");
    chats.fake.disk.lock().unwrap().image = Some(("image/gif".into(), b"again".to_vec()));
    let image = serde_json::json!({"type": "image", "id": "t:0", "data": "dG9sZA=="});
    let says = serde_json::json!({"type": "says", "id": "a", "turn": "t", "text": "here"});
    let said = format!("{image}\n{says}\n");
    std::fs::write(chats.fixture.root.join("say"), said).unwrap();
    let pane = chats.open();
    chats.say(pane, "say");
    let read = |id: &str| crate::server::chats::images::read(&chats.fixture.handle.state, pane, id);
    let told = Some(("image/png".to_owned(), b"told".to_vec()));
    until(|| read("t:0").unwrap() == told);
    // Another is still the CLI's record's to give.
    assert_eq!(read("t:1").unwrap().unwrap().1, b"again");
}

#[test]
fn a_request_too_large_for_a_frame_comes_in_parts_and_whole() {
    let mut chats = Chats::new("chat-large");
    let input = "x".repeat(3 * 1024 * 1024);
    let asks = serde_json::json!({"type": "asks", "id": "r1", "input": input});
    std::fs::write(chats.fixture.root.join("say"), format!("{asks}\n")).unwrap();
    let pane = chats.open();
    let id = chats.say(pane, "say");
    let ChatWaited::Blocked { requests } = chats.wait(pane, id) else {
        panic!("it asks");
    };
    assert!(requests[0].cut.is_some());
    let query = ChatRequestQuery { pane: None };
    assert_eq!(
        call!(chats.client, ListChatRequests(query)).unwrap().len(),
        1
    );
    let request = EntryId::new("r1");
    let mut data = Vec::new();
    loop {
        let part = ChatRequestPartQuery {
            pane,
            request: request.clone(),
            offset: data.len() as u64,
        };
        let part = call!(chats.client, GetChatRequest(part)).unwrap();
        data.extend(part.data);
        if data.len() as u64 == part.total {
            break;
        }
    }
    let whole: RequestContent = decode_chat_request(&data).unwrap();
    let RequestKind::Permission { input: there, .. } = whole.kind else {
        panic!("a permission");
    };
    assert_eq!(there.len(), input.len());
    let answer = ChatAnswer {
        pane,
        request,
        answer: RequestAnswer::Allow,
        by: me(),
    };
    call!(chats.client, AnswerChatRequest(answer)).unwrap();
    until(|| {
        chats
            .lines("got")
            .iter()
            .any(|line| line.contains(r#""answer":"allow""#))
    });
}

#[test]
fn a_search_covers_first_messages_besides_what_a_list_shows() {
    let mut chats = Chats::new("chat-search");
    let past = |id: &str, title: &str, first: &str| {
        let past = PastConversation {
            title: title.into(),
            ..past(id, "/work/api")
        };
        (past, first.to_owned())
    };
    chats.fake.disk.lock().unwrap().conversations = Ok(vec![
        past("a", "Login", "Fix the login\nthat is Flaky on Linux"),
        past("b", "Logout", "Remove it"),
    ]);
    let mut found = |search: &str| -> Vec<String> {
        let query = ConversationQuery {
            search: Some(search.into()),
            ..ConversationQuery::default()
        };
        let list = call!(chats.client, ListConversations(query)).unwrap();
        list.conversations
            .into_iter()
            .map(|it| it.session_id)
            .collect()
    };
    assert_eq!(found("flaky login"), ["a"]);
    assert_eq!(found("api main"), ["a", "b"]);
    assert!(found("flaky logout").is_empty());
}

/// However it falls: before its process starts, while that does, or with it there.
#[test]
fn a_chat_closed_as_it_opens_leaves_no_process() {
    let mut chats = Chats::new("chat-closed");
    // The Workspace stays by its shell.
    for pause in [0, 5, 10, 20, 40, 80, 160] {
        let pane = chats.open();
        thread::sleep(Duration::from_millis(pause));
        chats.close(pane);
    }
    thread::sleep(Duration::from_millis(500));
    until(|| {
        let pids = chats.lines("pids").into_iter();
        let mut pids = pids.map(|pid| pid.parse::<u32>().unwrap());
        pids.all(|pid| ProcessIdentity::of(pid).is_none())
    });
}

#[test]
fn removing_a_worktree_ends_the_chats_in_it_and_a_removal_that_fails_lets_them_go_on() {
    let mut chats = Chats::new("chat-worktree");
    let (repository, parent) = chats.fixture.repository(&mut chats.client);
    let create = LayoutCommand::CreateWorktree {
        parent_workspace_id: parent,
        branch: "feature/chat".into(),
        start: None,
        setup: condr_core::WorktreeSetup::Skip,
        folder: None,
        copy_include: false,
        chat: None,
    };
    let LayoutResult::WorkspaceCreated { workspace_id, .. } =
        chats.client.layout(create).unwrap().unwrap()
    else {
        panic!("a worktree");
    };
    let root = chats.fixture.session();
    let root = root
        .workspace(workspace_id)
        .unwrap()
        .root_directory()
        .to_owned();
    let pane = chats.try_open(ChatPlace::NewTab(workspace_id)).unwrap();
    let id = chats.say(pane, "hello");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
    let process = chats.process();
    std::fs::write(root.join("unsaved"), "mine").unwrap();
    let remove = |force| LayoutCommand::RemoveWorktree {
        workspace_id,
        force,
        delete_branch: false,
        teardown: condr_core::protocol::WorktreeTeardown::IfApproved,
    };
    chats.client.layout(remove(false)).unwrap().unwrap_err();
    let id = chats.say(pane, "still here");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);

    let process = if is_gone(process) {
        chats.process()
    } else {
        process
    };
    chats.client.layout(remove(true)).unwrap().unwrap();
    assert!(is_gone(process), "before the folder goes");
    assert!(!root.exists() && Path::new(&repository).exists());
    assert!(chats.fixture.session().pane(pane).is_none());
}

#[test]
fn a_task_starts_in_a_chat_with_its_text_as_the_first_message_and_no_file() {
    let mut chats = Chats::new("chat-task");
    let task = chats.task("/clear the cache", None);
    let start = |agent| TaskStart {
        task,
        place: None,
        agent,
        setup: WorktreeSetup::IfApproved,
        chat: true,
    };
    let refused = chats.try_start(start(AgentKind::Cursor)).unwrap_err();
    assert!(refused.is(kind::CHAT_UNSUPPORTED), "{refused:?}");
    let tabs = |chats: &Chats| {
        let session = chats.fixture.session();
        session.workspace(chats.workspace).unwrap().tabs().len()
    };
    assert_eq!(tabs(&chats), 1, "it opened nothing");

    let started = chats.try_start(start(AgentKind::Claude)).unwrap();
    assert_eq!(started.workspace_id, chats.workspace);
    assert_eq!(tabs(&chats), 2);
    let session = chats.fixture.session();
    let tab = session.tab(started.tab_id).unwrap();
    assert_eq!(tab.name(), "/clear the cache");
    let chat = tab.panes()[0].chat().expect("a Chat");
    assert_eq!(chat.directory, chats.fixture.root.join("work"));
    until(|| chats.agent_state(started.pane_id) == AgentState::Done);
    let got = chats.lines("got");
    let got = got.iter().map(|line| serde_json::from_str(line).unwrap());
    let sent: Vec<serde_json::Value> = got
        .filter(|line: &serde_json::Value| line["type"] == "message")
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["text"], "/clear the cache\n\nIt grows.\nFor ever.");
    assert_eq!(sent[0]["literal"], true, "it is no command");
    let state = chats.fixture.handle.state.lock().unwrap();
    let file = state.tasks.as_ref().unwrap().file(task);
    assert!(!file.exists());
}

/// ADR 0084: an Agent waits for the setup, in the shell that runs it, and does not follow one
/// that failed.
#[test]
fn a_worktrees_chat_takes_the_shells_place_once_the_setup_has_succeeded() {
    let mut chats = Chats::with(Fixture::marking_commands("chat-setup"));
    let (repository, parent) = chats.fixture.repository(&mut chats.client);
    let pane = chats.worktree(parent, "plain");
    until(|| chats.is_chat(pane));

    let setup = |command: &str| {
        let text = format!("[worktree]\nsetup = \"{command}\"\n");
        std::fs::write(repository.join("condr.toml"), text).unwrap();
    };
    setup("sleep 1; printf ok > setup-done");
    let pane = chats.worktree(parent, "ready");
    assert!(!chats.is_chat(pane), "the shell runs the setup");
    until(|| chats.is_chat(pane));
    let session = chats.fixture.session();
    let directory = &session.pane(pane).unwrap().chat().unwrap().directory;
    assert!(directory.join("setup-done").exists());
    let id = chats.say(pane, "hello");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);

    let start = |task, branch: &str| TaskStart {
        task,
        place: Some(StartPlace::NewWorktree {
            branch: Some(branch.into()),
            start: None,
            folder: None,
            copy_include: false,
        }),
        agent: AgentKind::Claude,
        setup: WorktreeSetup::Run(None),
        chat: true,
    };
    let task = chats.task("Fix it", Some(&repository));
    let pane = chats.try_start(start(task, "task")).unwrap().pane_id;
    assert!(chats.is_chat(pane), "it answers once the Agent has it");
    until(|| chats.agent_state(pane) == AgentState::Done);

    setup("exit 4");
    let task = chats.task("Fix it again", Some(&repository));
    let failed = chats.try_start(start(task, "failed-task")).unwrap();
    assert!(!chats.is_chat(failed.pane_id));
    let pane = chats.worktree(parent, "failed");
    until(|| {
        let state = chats.fixture.handle.state.lock().unwrap();
        state.setup_settled(pane) == Some(false)
    });
    thread::sleep(Duration::from_millis(300));
    assert!(!chats.is_chat(pane));
}

#[test]
fn a_past_conversation_goes_on_in_a_terminal_in_its_own_folder() {
    let mut chats = Chats::new("chat-resume");
    let root = chats.fixture.root.clone();
    let (gone, other) = (root.join("gone"), root.join("other"));
    std::fs::create_dir_all(&other).unwrap();
    let recorded = [past("lost", gone), past(SESSION, other.clone())];
    chats.fake.disk.lock().unwrap().conversations =
        Ok(recorded.map(|past| (past, String::new())).to_vec());
    let start = |pane: PaneId, id: &str, here: bool| {
        AgentRequest::StartAgent(AgentStart {
            name: format!("dev-{}", pane.as_u64()),
            kind: AgentKind::Claude,
            pane_id: pane,
            args: vec!["--verbose".into()],
            timeout_ms: 30_000,
            conversation: Some(id.into()),
            here,
        })
    };
    let refused = |chats: &Chats, pane: PaneId, id: &str| {
        let answer = chats.fixture.connect().agent(start(pane, id, false));
        answer.unwrap().unwrap_err()
    };
    // The script reports no state, so nobody waits for that.
    let runs = |chats: &Chats, pane: PaneId, id: &str, here: bool| {
        let (mut client, request) = (chats.fixture.connect(), start(pane, id, here));
        let before = chats.lines("runs").len();
        thread::spawn(move || client.agent(request));
        until(|| chats.lines("runs").len() > before);
        chats.lines("runs").pop().unwrap()
    };
    let pane = chats.shell();
    let unheard = refused(&chats, pane, "unheard-of");
    assert!(unheard.is(kind::CONVERSATION_NOT_FOUND), "{unheard:?}");
    let lost = refused(&chats, pane, "lost");
    assert!(lost.is(kind::FOLDER_MISSING), "{lost:?}");

    let ran = |folder: &Path, id: &str| format!("{} --resume {id} --verbose", folder.display());
    assert_eq!(runs(&chats, pane, SESSION, false), ran(&other, SESSION));
    let pane = chats.shell();
    let work = root.join("work");
    assert_eq!(runs(&chats, pane, "lost", true), ran(&work, "lost"));

    let chat = chats.open();
    let id = chats.say(chat, "hello");
    assert_eq!(chats.outcome(chat, id), TurnOutcome::Completed);
    let pane = chats.shell();
    let open = refused(&chats, pane, SESSION);
    assert!(open.is(kind::CONVERSATION_OPEN), "{open:?}");
    assert_eq!(open.details["pane"], chat.as_u64().to_string());
}

/// ADR 0115, "Compatibility": a Client from before Chats hears of the Agent as of one in a
/// terminal, and nothing it did not ask for.
#[test]
fn a_client_that_knows_no_chat_stays_and_sees_its_agent() {
    let mut chats = Chats::new("chat-old-client");
    let old = chats.fixture.connect();
    let bootstrap = old.bootstrap().unwrap();
    let (session, sequence) = (bootstrap.session_id, bootstrap.sequence);
    let mut old = old.into_stream();
    old.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    subscribe(&mut old, session, sequence);
    let pane = chats.open();
    let id = chats.say(pane, "hello");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
    let mut states = Vec::new();
    while states.last() != Some(&AgentState::Done) {
        match read_server(&mut old) {
            ServerMessage::Event {
                event: SessionEvent::AgentChanged { pane_id, agent },
                ..
            } => {
                assert_eq!(pane_id, pane);
                states.extend(agent.map(|agent| agent.state));
            }
            ServerMessage::Reply(reply) => panic!("it asked for nothing: {reply:?}"),
            _ => {}
        }
    }
    states.dedup();
    assert!(states.contains(&AgentState::Working), "{states:?}");
}

/// ADR 0082's delivery, through the Chat's own way in.
#[test]
fn a_team_reaches_a_member_in_a_chat_as_one_message_once_it_is_at_rest() {
    let mut chats = Chats::new("chat-team");
    let (lead, dev) = (chats.shell(), chats.open());
    let member = |name: &str, role: &str, pane| MemberRecord {
        name: name.into(),
        role: role.into(),
        pane,
        queue: Vec::new(),
    };
    let run = TeamRunId::from_u128(42);
    let record = TeamRunRecord {
        id: run,
        team: super::teams::team("pair"),
        workspace: chats.workspace,
        task: None,
        requester: None,
        members: vec![member("lead-1", "lead", lead), member("dev-1", "dev", dev)],
        log: Vec::new(),
        ended: false,
        numbers: [("lead".to_owned(), 1), ("dev".to_owned(), 1)].into(),
        requester_queue: Vec::new(),
        tabs: Vec::new(),
    };
    {
        let mut state = chats.fixture.handle.state.lock().unwrap();
        state.teams.as_mut().unwrap().insert_run(record);
    }
    let send = |chats: &Chats, caller: Option<PaneId>, message: &str| {
        let mut state = chats.fixture.handle.state.lock().unwrap();
        let action = RunAction::Send {
            to: "dev-1".into(),
            message: message.into(),
        };
        let request = TeamRunRequest {
            target: RunTarget::Run(run),
            caller,
            action,
        };
        super::teams::act(&mut state, request).unwrap();
    };
    let queued = |chats: &Chats| {
        let state = chats.fixture.handle.state.lock().unwrap();
        state.run_status(run).members[1].queued
    };
    let from_team = |chats: &Chats| -> Vec<String> {
        let got = chats.lines("got").into_iter();
        let got = got.map(|line| serde_json::from_str::<serde_json::Value>(&line).unwrap());
        let messages = got.filter(|line| line["literal"] == true);
        messages
            .map(|line| line["text"].as_str().unwrap().to_owned())
            .collect()
    };
    let go = chats.fixture.root.join("go");
    // It works until the file `go` is there.
    let work = |chats: &mut Chats| {
        let _ = std::fs::remove_file(&go);
        chats.say(dev, "hold");
        until(|| chats.agent_state(dev) == AgentState::Working);
    };
    let at_rest = |chats: &Chats| chats.agent_state(dev) == AgentState::Done;

    work(&mut chats);
    send(&chats, Some(lead), "one");
    send(&chats, None, "two");
    assert_eq!(queued(&chats), 2);
    assert!(from_team(&chats).is_empty());
    std::fs::write(&go, "").unwrap();
    until(|| from_team(&chats).len() == 1 && at_rest(&chats));
    let lead_says = format!("[team · from lead-1 (Pane {})]", lead.as_u64());
    let both = format!("{lead_says} one\n[team · from the user] two");
    assert_eq!(from_team(&chats), [both]);
    assert_eq!(queued(&chats), 0);
    let state = chats.client.call(ChatRequest::GetChatTurns(ChatRead {
        pane: dev,
        turns: 1,
    }));
    let Answer::GetChatTurns {
        outcome: Ok(read), ..
    } = state.unwrap()
    else {
        panic!("its Turns");
    };
    let sender = read.turns[0].0.sender.clone().unwrap();
    assert_eq!(sender.kind, SenderKind::TeamMember);
    assert_eq!(sender.name.as_deref(), Some("lead-1, user"));
    assert_eq!(sender.origin, Origin::Server);

    // What waits when it is stopped goes with the next one, whoever sends that.
    let stopped = |chats: &mut Chats, message: &str| {
        work(chats);
        send(chats, Some(lead), message);
        call!(
            chats.client,
            InterruptChat(ChatActor {
                pane: dev,
                by: me()
            })
        )
        .unwrap();
        std::fs::write(&go, "").unwrap();
        until(|| at_rest(chats));
        thread::sleep(Duration::from_millis(200));
        assert_eq!(queued(chats), 1);
    };
    stopped(&mut chats, "three");
    send(&chats, Some(lead), "four");
    until(|| from_team(&chats).len() == 2 && at_rest(&chats));
    let both = format!("{lead_says} three\n{lead_says} four");
    assert_eq!(from_team(&chats)[1], both);
    stopped(&mut chats, "five");
    chats.say(dev, "/model opus");
    until(|| from_team(&chats).len() == 3);
    assert_eq!(from_team(&chats)[2], format!("{lead_says} five"));

    // A restart sends none by itself.
    stopped(&mut chats, "six");
    let process = chats.process();
    chats.after(3 * 3600);
    until(|| is_gone(process));
    let paused = {
        let mut state = chats.fixture.handle.state.lock().unwrap();
        state.restore_chats(Default::default());
        state.chats.is_paused(dev)
    };
    assert!(paused);
}

#[test]
fn what_an_agent_left_running_ends_with_its_chat_once_someone_said_so() {
    let mut chats = Chats::new("chat-left-running");
    let pane = chats.open();
    let id = chats.say(pane, "serve");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
    let process = chats.process();
    let mut handover = Handover {
        pane,
        to_chat: false,
        end_others: false,
    };
    let refused = call!(chats.client, HandOver(handover)).unwrap_err();
    assert!(refused.is(kind::OTHER_PROCESSES), "{refused:?}");
    assert_eq!(refused.details["processes"], "npm run dev");
    assert!(!is_gone(process));
    handover.end_others = true;
    let step = call!(chats.client, HandOver(handover));
    assert_eq!(step, Ok(HandoverProgress::Ending));
    until(|| is_gone(process) && !chats.is_chat(pane));
}

/// A Chat in which three messages were answered.
fn talked(chats: &mut Chats) -> (PaneId, [MessageId; 3]) {
    let pane = chats.open();
    let ids = ["one", "two", "three"].map(|text| {
        let id = chats.say(pane, text);
        assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
        id
    });
    (pane, ids)
}

/// The messages and answers in a Chat.
fn said(chats: &Chats, pane: PaneId) -> Vec<String> {
    let mut client = chats.fixture.connect();
    let read = ChatRead { pane, turns: 9 };
    let turns = call!(client, GetChatTurns(read)).unwrap().turns;
    let entries = turns.into_iter().flat_map(|(_, entries)| entries);
    let texts = entries.filter_map(|entry| match entry.content {
        EntryContent::User(message) => Some(plain_text(&message.parts)),
        EntryContent::Answer { text } => Some(text),
        _ => None,
    });
    texts.collect()
}

fn last_hello(chats: &Chats) -> String {
    let mut lines = chats.lines("got").into_iter();
    lines.rfind(|line| line.contains("hello")).unwrap()
}

#[test]
fn an_edited_message_goes_again_and_a_waiter_on_what_it_cut_hears_so() {
    let mut chats = Chats::new("chat-edit");
    let (pane, [one, two, _]) = talked(&mut chats);
    let old = chats.process();
    let cut = chats.say(pane, "stay");
    let waits = std::thread::scope(|scope| {
        let mut client = chats.fixture.connect();
        let waits = scope.spawn(move || {
            let wait = ChatWait {
                pane,
                id: cut,
                timeout_ms: 20_000,
                caller: None,
            };
            call!(client, WaitForChatMessage(wait)).unwrap()
        });
        until(|| chats.agent_state(pane) == AgentState::Working);
        let id = MessageId::from_uuid(uuid::Uuid::new_v4());
        let edited = ChatSend {
            replaces: Some(EntryId::new(two.to_string())),
            ..ChatSend::new(pane, id, vec![MessagePart::Text("2".into())], me())
        };
        call!(chats.client, SendChatMessage(edited)).unwrap();
        assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
        waits.join().unwrap()
    });
    let ChatWaited::Ended { turn, .. } = waits else {
        panic!("{waits:?}");
    };
    assert_eq!(turn.outcome, TurnOutcome::Interrupted);
    assert_eq!(said(&chats, pane), ["one", "done", "2", "done"]);
    until(|| is_gone(old));
    let hello = last_hello(&chats);
    assert!(hello.contains(&format!(r#""until":"t-{one}""#)), "{hello}");
}

#[test]
fn an_edit_that_waits_for_the_conversation_holds_up_no_stop() {
    let mut chats = Chats::new("chat-edit-stop");
    let (pane, [one, ..]) = talked(&mut chats);
    let old = chats.process();
    // Only a process can tell it, and that says nothing.
    chats.fake.disk.lock().unwrap().record.1 = RecordRead::AskProcess;
    std::fs::write(chats.fixture.root.join("deaf"), "").unwrap();
    chats.after(3 * 3600);
    until(|| is_gone(old));
    let state = &chats.fixture.handle.state;
    until(|| !state.lock().unwrap().has_conversation(pane));
    std::thread::scope(|scope| {
        let mut client = chats.fixture.connect();
        let edits = scope.spawn(move || {
            let id = MessageId::from_u128(9);
            let edited = ChatSend {
                replaces: Some(EntryId::new(one.to_string())),
                ..ChatSend::new(pane, id, vec![MessagePart::Text("1".into())], me())
            };
            call!(client, SendChatMessage(edited))
        });
        until(|| chats.lines("pids").len() == 2);
        chats.fixture.handle.stop();
        let refused = edits.join().unwrap().unwrap_err();
        assert!(refused.is(kind::SERVER_STOPPING), "{refused:?}");
    });
}

#[test]
fn a_fork_is_a_chat_in_a_tab_of_its_own() {
    let mut chats = Chats::new("chat-fork");
    let (pane, [_, two, three]) = talked(&mut chats);
    let fork = |turn: Option<MessageId>| ChatFork {
        pane,
        turn: turn.map(|id| TurnId::new(format!("t-{id}"))),
        by: me(),
    };
    let opened = call!(chats.client, ForkChat(fork(Some(two)))).unwrap();
    assert_eq!(opened.workspace, chats.workspace);
    assert_ne!(opened.pane, pane);
    let content = |pane| {
        let session = chats.fixture.session();
        session.pane(pane).unwrap().chat().unwrap().clone()
    };
    let point = content(opened.pane).fork_of.unwrap();
    assert_eq!(point.session_id, SESSION);
    assert_eq!(point.until.last, TurnId::new(format!("t-{two}")));
    let next = point.until.next.unwrap();
    assert_eq!(next, TurnId::new(format!("t-{three}")));
    assert_eq!(said(&chats, pane).len(), 6, "nothing changed there");

    let last = call!(chats.client, ForkChat(fork(None))).unwrap();
    let point = content(last.pane).fork_of.unwrap();
    assert_eq!(point.until.last, TurnId::new(format!("t-{three}")));
    let gone = fork(Some(MessageId::from_u128(7)));
    let refused = call!(chats.client, ForkChat(gone)).unwrap_err();
    assert!(refused.is(kind::NO_CONVERSATION), "{refused:?}");
}

/// Has the Pane go on in a terminal, and says why it did not.
fn to_terminal(chats: &mut Chats, pane: PaneId) -> Result<(), Failure> {
    let handover = Handover {
        pane,
        to_chat: false,
        end_others: false,
    };
    let mut stream = chats.fixture.connect().into_stream();
    let overview = chats.client.overview();
    let call = Call {
        id: 9,
        server_id: overview.server_id,
        session_id: overview.session_id,
        request: ChatRequest::HandOver(handover).into(),
    };
    condr_core::protocol::write_message(&mut stream, &ClientMessage::Call(call)).unwrap();
    loop {
        if let ServerMessage::Reply(reply) = read_server(&mut stream) {
            match reply.outcome {
                Err(failure) => return Err(failure),
                Ok(_) if !reply.more => return Ok(()),
                Ok(_) => {}
            }
        }
    }
}

/// There is no conversation to go on with, so nothing of the Chat stays: a new shell, in the
/// Chat's directory, that a Chat can take the place of again.
#[test]
fn a_chat_nothing_was_said_in_gives_its_place_to_a_new_shell() {
    let mut chats = Chats::new("chat-switch");
    let pane = chats.open();
    chats.until_phase(pane, |phase| *phase == ChatPhase::Ready);
    let process = chats.process();
    let folder = |chats: &Chats| {
        let session = chats.fixture.session();
        session.pane(pane).unwrap().cwd().unwrap().to_owned()
    };
    let before = folder(&chats);
    assert_eq!(to_terminal(&mut chats, pane), Ok(()));
    assert!(!chats.is_chat(pane));
    assert_eq!(folder(&chats), before);
    until(|| is_gone(process));
    {
        let state = chats.fixture.handle.state.lock().unwrap();
        assert!(state.terminals.running(pane).is_some());
        assert!(state.agent_info(pane).is_none());
        let content = state.session.pane(pane).unwrap();
        assert!(content.agent_resume().is_none());
    }
    assert_eq!(chats.try_open(ChatPlace::InsteadOf(pane)).unwrap(), pane);
    let id = chats.say(pane, "hello");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
}

/// Its Chat goes on, and no terminal has the conversation as well.
#[test]
fn a_handover_whose_old_process_does_not_end_changes_nothing() {
    let mut chats = Chats::new("chat-stays");
    let pane = chats.open();
    let id = chats.say(pane, "hello");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
    let state = Arc::clone(&chats.fixture.handle.state);
    state.lock().unwrap().chat_never_ends(pane);
    let failure = to_terminal(&mut chats, pane).unwrap_err();
    assert!(failure.is(kind::REJECTED), "{failure:?}");
    assert!(failure.message.contains("still runs"), "{failure:?}");
    assert!(chats.is_chat(pane));
    let id = chats.say(pane, "still there");
    assert_eq!(chats.outcome(pane, id), TurnOutcome::Completed);
}

#[test]
fn a_resume_in_vain_is_given_up_however_long_its_terminal_has_run() {
    let fixture = Fixture::new("resume-in-vain");
    let mut client = fixture.connect();
    fixture.workspace(&mut client, &fixture.root);
    let pane = fixture
        .handle
        .state
        .lock()
        .unwrap()
        .terminals
        .iter()
        .next()
        .unwrap()
        .0;
    for _ in 0..2 {
        fixture.handle.state.lock().unwrap().resumed_in_vain(pane);
        let deadline = Instant::now() + Duration::from_secs(10);
        while fixture.handle.state.lock().unwrap().resume_reserved(pane) {
            assert!(Instant::now() < deadline, "it is waited for without end");
            thread::sleep(Duration::from_millis(20));
        }
    }
}
