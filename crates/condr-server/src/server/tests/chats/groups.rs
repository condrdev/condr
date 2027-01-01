//! Group chats (ADR 0120) whose Members are processes: a script that answers what the test
//! says it does. The rules alone are in `groups::group`.

use super::*;
use condr_client::group::GroupModel;
use condr_core::chat::{ChatOffer, RequestOutcome};
use condr_core::group::{GroupEntryContent, GroupMemberState, GroupPause, GroupState};
use condr_core::protocol::{
    ChatFileQuery, ChatOfferQuery, GroupMemberAdd, GroupMemberRemove, GroupMessageRef,
    GroupPageRequest, GroupRequest, GroupResponse, GroupSend, GroupSent, GroupStart, GroupTarget,
    Reply, TeamRequest,
};
use condr_core::{AgentSnapshot, GroupContent, Role, RoleSettings, Team};

/// Each line of the file `say-<member>` is what becomes of one message: an answer, or `hold`
/// until there is a file `go`, `stay` until it is steered or interrupted, `ask` and go on
/// with the answer, or `fail`. Without one it says `done`. While there is a file `slow` none
/// is ready.
const MEMBER: &str = r#"#!/bin/sh
echo $$ >> '{root}/pids'
turn=
says() {
  echo '{"type":"says","id":"a-'$turn'","turn":"'$turn'","text":"'"$1"'"}'
  echo '{"type":"ended","turn":"'$turn'"}'
}
while IFS= read -r line; do
  printf '%s\n' "$line" >> '{root}'/got-$$
  case "$line" in
    *'"type":"hello"'*)
      id=${line#*'"new":"'}; id=${id#*'"resume":"'}; id=${id%%'"'*}
      echo '{"type":"session","id":"'$id'"}'
      echo '{"type":"offer"}'
      while [ -e '{root}/slow' ]; do sleep 0.05; done
      echo '{"type":"ready"}' ;;
    *'"type":"interrupt"'*)
      echo '{"type":"ended","turn":"'$turn'","outcome":"interrupted"}' ;;
    *'"type":"answer"'*) says "$line_said" ;;
    *'"type":"message"'*'"steer":true'* | *'"steer":true'*'"type":"message"'*) says steered ;;
    *'"type":"message"'*)
      id=${line#*'"id":"'}; id=${id%%'"'*}
      case "$line" in
        *'you=\"'*) you=${line#*'you=\"'}; you=${you%%'\"'*} ;;
      esac
      turn=t-$id
      echo '{"type":"started","turn":"'$turn'","message":"'$id'"}'
      said=done
      case "$line" in
        *'"text":"/clear"'*) echo '{"type":"session","id":"s-'$id'"}'; says cleared; continue ;;
      esac
      if [ -s '{root}'/say-$you ]; then
        said=$(head -n1 '{root}'/say-$you)
        tail -n +2 '{root}'/say-$you > '{root}'/rest-$you
        mv '{root}'/rest-$you '{root}'/say-$you
      fi
      case "$said" in
        hold) until [ -e '{root}/go' ]; do sleep 0.05; done; says held ;;
        stay) ;;
        ask)
          line_said=allowed
          echo '{"type":"asks","id":"r-'$id'","turn":"'$turn'","input":"rm -rf old"}' ;;
        fail) echo '{"type":"ended","turn":"'$turn'","outcome":"failed","detail":"over the limit"}' ;;
        *) says "$said" ;;
      esac ;;
  esac
done
"#;

fn role(name: &str) -> Role {
    Role {
        name: name.into(),
        agent: AgentKind::Claude,
        description: String::new(),
        prompt: format!("You are the {name}."),
        leader: name == "lead",
        settings: RoleSettings::default(),
    }
}

fn team() -> Team {
    let mut review = role("review");
    review.settings.model = Some("opus".into());
    Team {
        id: None,
        name: "pair".into(),
        description: String::new(),
        max_members: 4,
        roles: vec![role("lead"), role("dev"), review],
    }
}

/// A Workspace with a group chat whose Members do as [`MEMBER`] says.
struct Crew {
    chats: Chats,
    group: PaneId,
}

impl Crew {
    fn new(name: &str) -> Self {
        let mut chats = Chats::new(name);
        let script = MEMBER.replace("{root}", chats.fixture.root.to_str().unwrap());
        std::fs::write(chats.fixture.root.join("agent"), script).unwrap();
        let kept = chats.client.team(TeamRequest::SetTeam(team())).unwrap();
        kept.unwrap();
        let mut crew = Self {
            chats,
            group: PaneId::from_u64(0),
        };
        crew.group = crew.start(me()).unwrap();
        crew
    }

    /// What the Chats were given. Each process has a file of its own: lines this long, which two
    /// write into one, end up in each other.
    fn got(&self) -> Vec<String> {
        let files = std::fs::read_dir(&self.chats.fixture.root).unwrap();
        let names = files.map(|file| file.unwrap().file_name().into_string().unwrap());
        let got = names.filter(|name| name.starts_with("got-"));
        got.flat_map(|name| self.chats.lines(&name)).collect()
    }

    fn start(&mut self, by: Caller) -> Result<PaneId, Failure> {
        let start = GroupStart {
            team: "pair".into(),
            workspace: Some(self.chats.workspace),
            message: None,
            by,
        };
        match self.call(GroupRequest::StartGroup(start))? {
            GroupResponse::StartGroup(started) => Ok(started.group),
            other => panic!("{other:?}"),
        }
    }

    fn call(&mut self, request: GroupRequest) -> Result<GroupResponse, Failure> {
        self.chats.client.group(request).unwrap()
    }

    fn target(&self) -> GroupTarget {
        GroupTarget::of(self.group, me())
    }

    /// What `member` makes of the messages it is given, one line each.
    fn will(&self, member: &str, says: &[&str]) {
        let lines = says.iter().map(|line| format!("{line}\n"));
        let file = self.chats.fixture.root.join(format!("say-{member}"));
        std::fs::write(file, lines.collect::<String>()).unwrap();
    }

    fn message(&self, text: &str) -> GroupSend {
        GroupSend {
            target: self.target(),
            id: MessageId::from_uuid(uuid::Uuid::new_v4()),
            parts: vec![MessagePart::Text(text.into())],
            to: Vec::new(),
            reply_to: None,
            steer: false,
        }
    }

    fn send(&mut self, message: GroupSend) -> GroupSent {
        match self.call(GroupRequest::SendGroupMessage(message)).unwrap() {
            GroupResponse::SendGroupMessage(sent) => sent,
            other => panic!("{other:?}"),
        }
    }

    fn say(&mut self, text: &str) -> GroupSent {
        self.send(self.message(text))
    }

    fn state(&self) -> GroupState {
        let mut client = self.chats.fixture.connect();
        let request = GroupRequest::GetGroup(self.target());
        match client.group(request).unwrap().unwrap() {
            GroupResponse::GetGroup(status) => status.state,
            other => panic!("{other:?}"),
        }
    }

    fn member(&self, name: &str) -> GroupMemberState {
        let members = self.state().members.into_iter();
        let mut named = members.filter(|member| member.name == name);
        named.next().expect("it is in the group")
    }

    fn pane(&self, name: &str) -> PaneId {
        self.member(name).pane
    }

    /// All that was said, each as a line.
    fn log(&self) -> Vec<String> {
        let mut client = self.chats.fixture.connect();
        let page = GroupRequest::GetGroupEntries(GroupPageRequest {
            target: self.target(),
            before: None,
            limit: 1000,
        });
        let GroupResponse::GetGroupEntries(page) = client.group(page).unwrap().unwrap() else {
            panic!("its entries");
        };
        let entries = page.entries.into_iter();
        let lines = entries.filter_map(|entry| match entry.content {
            GroupEntryContent::Message(message) => {
                let from = message.from.name.unwrap_or_else(|| "user".into());
                let to = message.to.join(", ");
                Some(format!("{from} -> {to}: {}", plain_text(&message.parts)))
            }
            GroupEntryContent::Joined { .. } => None,
            GroupEntryContent::Failed { member, detail } => Some(format!("{member} ! {detail}")),
            GroupEntryContent::Answered {
                member,
                request,
                outcome,
                ..
            } => Some(format!("{member} ? {request} {outcome:?}")),
            GroupEntryContent::Stopped { .. } => Some("stopped".into()),
            other => Some(format!("{other:?}")),
        });
        lines.collect()
    }

    /// What every Client is told of its Pane.
    fn shown(&self) -> AgentSnapshot {
        let agents = self.bootstrap().agents.into_iter();
        let mut agents = agents.filter(|agent| agent.pane_id == self.group);
        agents.next().expect("its Agent").agent
    }

    fn until_state(&self, state: AgentState) {
        until(|| self.shown().state == state);
    }

    /// The Client's session, as one that connects now gets it.
    fn bootstrap(&self) -> condr_core::protocol::SessionBootstrap {
        self.chats.fixture.connect().bootstrap().unwrap().clone()
    }
}

/// The whole of it: nobody runs before someone speaks, the Leader asks two, hears both, and
/// what it says in the end is the person's.
#[test]
fn a_leader_asks_two_members_and_answers_the_person() {
    let mut crew = Crew::new("group-crew");
    assert!(crew.chats.lines("pids").is_empty());
    assert_eq!(crew.shown().state, AgentState::Idle);
    crew.will(
        "lead",
        &["@dev @review look at it", "one answered", "all done"],
    );
    crew.will("dev", &["fine"]);
    // Until the Leader has the first answer, so that there are two.
    crew.will("review", &["hold"]);
    assert_eq!(crew.say("is it ready?").to, ["lead"]);
    until(|| crew.log().len() == 4 && crew.member("lead").state != AgentState::Working);
    crew.until_state(AgentState::Working);
    std::fs::write(crew.chats.fixture.root.join("go"), "").unwrap();
    crew.until_state(AgentState::Done);
    assert_eq!(
        crew.log(),
        [
            "user -> lead: is it ready?",
            "lead -> dev, review: @dev @review look at it",
            "dev -> lead: fine",
            "lead -> : one answered",
            "review -> lead: held",
            "lead -> : all done",
        ]
    );
    assert_eq!(crew.chats.lines("pids").len(), 3);

    // Each Member's Chat is one, with what its Role says, and has only what it was given.
    let review = crew.pane("review");
    let session = crew.chats.fixture.session();
    let chat = session.pane(review).unwrap().chat().unwrap();
    assert_eq!(chat.model.as_deref(), Some("opus"));
    let shown = crew.chats.shown(review);
    assert!(matches!(shown.phase, ChatPhase::Ready), "{shown:?}");

    // Only the group's Pane has an Agent to who does not watch it.
    let bootstrap = crew.bootstrap();
    let agents: Vec<PaneId> = bootstrap.agents.iter().map(|agent| agent.pane_id).collect();
    assert_eq!(agents, [crew.group]);
}

/// What is said to an Agent that works joins its Turn, or waits and can be taken back.
#[test]
fn a_message_to_a_working_member_joins_its_turn_or_waits() {
    let mut crew = Crew::new("group-steer");
    crew.will("lead", &["stay", "stay"]);
    crew.say("one");
    until(|| crew.member("lead").state == AgentState::Working);
    until(|| crew.got().iter().any(|line| line.contains("\"message\"")));
    let waits = crew.say("two");
    assert!(waits.queued);
    let id = crew.state().queue[0].message.id;
    let target = crew.target();
    let taken = crew.call(GroupRequest::TakeBackGroupMessage(GroupMessageRef {
        target,
        id,
    }));
    let Ok(GroupResponse::TakeBackGroupMessage(draft)) = taken else {
        panic!("{taken:?}");
    };
    assert_eq!(plain_text(&draft.parts), "two");
    let joins = GroupSend {
        steer: true,
        ..crew.message("three")
    };
    assert!(!crew.send(joins).queued);
    crew.until_state(AgentState::Done);
    assert_eq!(
        crew.log(),
        [
            "user -> lead: one",
            "user -> lead: three",
            "lead -> : steered"
        ]
    );
}

/// A Member's Request is the group's, by the Member's name, and is answered in its Chat.
#[test]
fn a_members_request_is_answered_from_the_group() {
    let mut crew = Crew::new("group-request");
    crew.will("dev", &["ask"]);
    crew.say("@dev clean up");
    crew.until_state(AgentState::Blocked);
    let dev = crew.pane("dev");
    let detail = crew.shown().detail.unwrap();
    assert!(detail.starts_with("dev: "), "{detail}");
    let list = ChatRequestQuery { pane: Some(dev) };
    let requests = call!(crew.chats.client, ListChatRequests(list)).unwrap();
    let answer = ChatAnswer {
        pane: dev,
        request: requests[0].1.id.clone(),
        answer: RequestAnswer::Allow,
        by: me(),
    };
    call!(crew.chats.client, AnswerChatRequest(answer)).unwrap();
    crew.until_state(AgentState::Done);
    let log = crew.log();
    assert_eq!(log.len(), 3, "{log:?}");
    assert!(log[1].starts_with("dev ? "), "{log:?}");
    assert!(
        log[1].ends_with(&format!("{:?}", RequestOutcome::Allowed)),
        "{log:?}"
    );
    assert_eq!(log[2], "dev -> : allowed");
}

/// What failed goes on from the group or from the Member's own Chat, which is the same, and
/// its answer is who asked's.
#[test]
fn a_member_that_failed_is_tried_again() {
    let mut crew = Crew::new("group-retry");
    crew.will("lead", &["@dev write it", "thanks"]);
    crew.will("dev", &["fail", "written"]);
    crew.say("go");
    crew.until_state(AgentState::Error);
    assert_eq!(crew.log()[2], "dev ! over the limit");
    assert_eq!(
        crew.member("lead").state,
        AgentState::Idle,
        "it is not told"
    );
    let pane = crew.pane("dev");
    call!(
        crew.chats.client,
        ContinueChat(ChatActor { pane, by: me() })
    )
    .unwrap();
    crew.until_state(AgentState::Done);
    assert_eq!(
        crew.log()[3..],
        ["dev -> lead: written", "lead -> : thanks"]
    );
}

#[test]
fn stop_interrupts_everyone_and_continue_gives_what_waits() {
    let mut crew = Crew::new("group-stop");
    crew.will("lead", &["stay", "here"]);
    crew.will("dev", &["stay"]);
    crew.say("@lead @dev go");
    let works = |name| crew.member(name).state == AgentState::Working;
    until(|| works("lead") && works("dev"));
    let messages = |line: &String| line.contains("\"message\"");
    until(|| crew.got().iter().filter(|line| messages(line)).count() == 2);
    assert!(crew.say("and quickly").queued);
    let target = crew.target();
    crew.call(GroupRequest::StopGroup(target)).unwrap();
    until(|| {
        crew.state().paused == Some(GroupPause::Stopped)
            && crew
                .state()
                .members
                .iter()
                .all(|m| m.state == AgentState::Idle)
    });
    assert_eq!(crew.log(), ["user -> lead, dev: @lead @dev go", "stopped"]);
    assert_eq!(crew.shown().state, AgentState::Blocked);
    crew.call(GroupRequest::ContinueGroup(target)).unwrap();
    crew.until_state(AgentState::Done);
    assert_eq!(
        crew.log()[2..],
        ["user -> lead: and quickly", "lead -> : here"]
    );
    let again = crew.call(GroupRequest::ContinueGroup(target)).unwrap_err();
    assert!(again.is(kind::NOTHING_TO_CONTINUE), "{again:?}");
}

/// In its own Chat, before its Agent has read the message: that waits there, which the group
/// says and lets go on.
#[test]
fn a_member_interrupted_before_it_reads_goes_on_from_the_group() {
    let mut crew = Crew::new("group-unread");
    let slow = crew.chats.fixture.root.join("slow");
    std::fs::write(&slow, "").unwrap();
    crew.say("@dev go");
    until(|| !crew.got().is_empty());
    let pane = crew.pane("dev");
    let actor = ChatActor { pane, by: me() };
    call!(crew.chats.client, InterruptChat(actor)).unwrap();
    crew.until_state(AgentState::Blocked);
    assert_eq!(crew.state().paused, Some(GroupPause::Stopped));
    std::fs::remove_file(slow).unwrap();
    let target = crew.target();
    crew.call(GroupRequest::ContinueGroup(target)).unwrap();
    crew.until_state(AgentState::Done);
    assert_eq!(crew.log(), ["user -> dev: @dev go", "dev -> : done"]);
}

/// A Member's Pane is the group's: the layout leaves it alone, and it goes with it.
#[test]
fn members_go_with_the_group_and_by_nothing_else() {
    let mut crew = Crew::new("group-panes");
    crew.say("@所有人 hello");
    crew.until_state(AgentState::Done);
    let (lead, dev) = (crew.pane("lead"), crew.pane("dev"));
    let other = crew.chats.shell();
    for command in [
        LayoutCommand::ClosePane { pane_id: dev },
        LayoutCommand::FocusPane { pane_id: dev },
        LayoutCommand::SplitPane {
            pane_id: dev,
            direction: SplitDirection::Horizontal,
            focus: true,
        },
        LayoutCommand::MovePane {
            pane_id: dev,
            target_pane_id: other,
            side: condr_core::PaneDirection::Left,
        },
    ] {
        let refused = crew.chats.client.layout(command.clone()).unwrap();
        assert!(refused.is_err(), "{command:?}");
    }
    let handover = Handover {
        pane: dev,
        to_chat: false,
        end_others: false,
    };
    let refused = call!(crew.chats.client, HandOver(handover)).unwrap_err();
    assert!(refused.is(kind::NOT_ALLOWED), "{refused:?}");

    let target = crew.target();
    let add = |role: &str| {
        let role = role.to_owned();
        GroupRequest::AddGroupMember(GroupMemberAdd { target, role })
    };
    let added = crew.call(add("dev")).unwrap();
    let GroupResponse::AddGroupMember(added) = added else {
        panic!("{added:?}");
    };
    assert_eq!(
        (added.name.as_str(), added.state),
        ("dev-2", AgentState::Idle)
    );
    assert!(crew.call(add("dev")).unwrap_err().is(kind::TEAM_FULL));
    assert!(
        crew.call(add("ops")).unwrap_err().is(kind::TEAM_FULL) || crew.call(add("ops")).is_err()
    );
    let remove = |member: &str| {
        let member = member.to_owned();
        GroupRequest::RemoveGroupMember(GroupMemberRemove { target, member })
    };
    let refused = crew.call(remove("lead")).unwrap_err();
    assert!(refused.is(kind::NOT_ALLOWED), "{refused:?}");
    assert!(
        crew.call(remove("ops"))
            .unwrap_err()
            .is(kind::MEMBER_NOT_FOUND)
    );
    let running = crew.chats.lines("pids").len();
    crew.call(remove("dev")).unwrap();
    assert!(!crew.chats.is_chat(dev));
    assert!(crew.chats.fixture.session().pane(dev).is_none());

    let processes = crew.chats.lines("pids").into_iter();
    let processes: Vec<_> = processes
        .filter_map(|pid| ProcessIdentity::of(pid.parse().unwrap()))
        .collect();
    assert_eq!(running, 3);
    let group = crew.group;
    crew.chats.close(group);
    until(|| processes.iter().all(|process| is_gone(*process)));
    assert!(!crew.chats.is_chat(lead));
    let gone = crew.call(GroupRequest::GetGroup(target)).unwrap_err();
    assert!(gone.is(kind::GROUP_NOT_FOUND), "{gone:?}");
}

#[test]
fn a_start_says_what_is_missing_and_opens_nothing() {
    let mut crew = Crew::new("group-refused");
    let tabs = |crew: &Crew| crew.chats.fixture.session().workspaces()[0].tabs().len();
    let before = tabs(&crew);
    let start = |crew: &mut Crew, name: &str, workspace| {
        let start = GroupStart {
            team: name.into(),
            workspace,
            message: None,
            by: me(),
        };
        crew.call(GroupRequest::StartGroup(start)).unwrap_err().kind
    };
    let here = Some(crew.chats.workspace);
    assert_eq!(start(&mut crew, "trio", here), kind::TEAM_NOT_FOUND);
    assert_eq!(start(&mut crew, "pair", None), kind::WORKSPACE_NOT_FOUND);
    let nowhere = Some(WorkspaceId::from_u64(999));
    assert_eq!(start(&mut crew, "pair", nowhere), kind::WORKSPACE_NOT_FOUND);

    // A Team from before, one of whose Agents has no Chat, and one that is not installed.
    let mut old = team();
    old.name = "old".into();
    old.roles[1].agent = AgentKind::Copilot;
    let refused = crew.chats.client.team(TeamRequest::SetTeam(old.clone()));
    assert!(refused.unwrap().unwrap_err().is(kind::INVALID_TEAM));
    old.roles[1].agent = AgentKind::Codex;
    let kept = crew.chats.client.team(TeamRequest::SetTeam(old)).unwrap();
    kept.unwrap();
    assert_eq!(start(&mut crew, "old", here), kind::AGENT_UNAVAILABLE);
    assert_eq!(tabs(&crew), before);
}

/// Without a name, a Call means the caller's own group chat, or the only one where it is.
#[test]
fn a_command_means_the_group_of_its_pane() {
    let mut crew = Crew::new("group-named");
    let chat = crew.chats.open();
    let by = |pane| Caller {
        pane: Some(pane),
        origin: Origin::Cli,
    };
    let named = |crew: &mut Crew, pane| {
        let target = GroupTarget {
            group: None,
            by: by(pane),
        };
        let found = crew.call(GroupRequest::GetGroup(target));
        found.map(|found| match found {
            GroupResponse::GetGroup(status) => status.group,
            other => panic!("{other:?}"),
        })
    };
    let (first, dev) = (crew.group, crew.pane("dev"));
    assert_eq!(
        named(&mut crew, chat),
        Ok(first),
        "the Workspace's only one"
    );
    let opened = crew.start(by(chat)).unwrap();
    assert_eq!(named(&mut crew, chat), Ok(opened), "the one it opened");
    assert_eq!(named(&mut crew, dev), Ok(first), "the one it is in");
    let other = crew.chats.shell();
    let refused = named(&mut crew, other).unwrap_err();
    assert!(refused.is(kind::GROUP_REQUIRED), "{refused:?}");
    let ids = format!("{}, {}", first.as_u64(), opened.as_u64());
    assert_eq!(refused.details["groups"], ids);
}

/// An Agent from outside that opened one hears what is said to it in its own Chat.
#[test]
fn a_requester_hears_its_answer_in_its_chat() {
    let mut crew = Crew::new("group-requester");
    let chat = crew.chats.open();
    let id = crew.chats.say(chat, "hello");
    assert_eq!(crew.chats.outcome(chat, id), TurnOutcome::Completed);
    let by = Caller {
        pane: Some(chat),
        origin: Origin::Cli,
    };
    crew.group = crew.start(by).unwrap();
    assert_eq!(crew.state().requester, Some(chat));
    crew.will("lead", &["ready"]);
    let mut asked = crew.message("is it ready?");
    asked.target.by = by;
    crew.send(asked);
    let heard = || {
        let mut got = crew.got().into_iter();
        got.any(|line| line.contains("[pair · lead] ready"))
    };
    until(heard);
    // It did not ask, so nothing it says now goes back.
    until(|| crew.chats.agent_state(chat) == AgentState::Done);
    assert_eq!(crew.log().len(), 2);
    assert_eq!(crew.shown().state, AgentState::Idle);
}

/// A new conversation in a Member's Chat is told again how the group works.
#[test]
fn a_cleared_member_is_told_everything_again() {
    let mut crew = Crew::new("group-clear");
    crew.say("@dev one");
    crew.until_state(AgentState::Done);
    let about = |crew: &Crew| {
        let got = crew.got().into_iter();
        got.filter(|line| line.contains("You are the dev.")).count()
    };
    assert_eq!(about(&crew), 1);
    crew.say("@dev two");
    until(|| crew.log().len() == 4);
    assert_eq!(about(&crew), 1);
    let pane = crew.pane("dev");
    let id = crew.chats.say(pane, "/clear");
    assert_eq!(crew.chats.outcome(pane, id), TurnOutcome::Completed);
    crew.say("@dev three");
    until(|| crew.log().len() == 6);
    assert_eq!(about(&crew), 2);
}

/// Every update adds up to the group, and the watch ends with a cancel, its group or none.
#[test]
fn a_group_watch_sends_it_whole_then_each_change_until_cancelled() {
    let mut crew = Crew::new("group-watch");
    crew.say("one");
    crew.until_state(AgentState::Done);
    let (server_id, session_id) = {
        let state = crew.chats.fixture.handle.state.lock().unwrap();
        (state.server_id, state.session_id)
    };
    let mut stream = crew.chats.fixture.connect().into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let watch = |stream: &mut EndpointStream, id, group| {
        let request: Request = GroupRequest::WatchGroup(GroupTarget::of(group, me())).into();
        let call = Call {
            id,
            server_id,
            session_id,
            request: request.clone(),
        };
        condr_core::protocol::write_message(stream, &ClientMessage::Call(call)).unwrap();
        request
    };
    let reply = |stream: &mut EndpointStream| loop {
        if let ServerMessage::Reply(reply) = read_server(stream) {
            break reply;
        }
    };
    let request = watch(&mut stream, 5, crew.group);
    let mut model = GroupModel::default();
    let take = |reply: Reply, model: &mut GroupModel| {
        assert!(reply.more);
        let Answer::WatchGroup { outcome, .. } = request.clone().answer(reply.id, reply.outcome)
        else {
            panic!("the watch's own");
        };
        model.apply(outcome.unwrap())
    };
    assert!(take(reply(&mut stream), &mut model).replaced);
    assert_eq!(model.entries().len(), 2);
    assert_eq!(model.members().len(), 3);
    crew.say("@dev two");
    while model.entries().len() < 4 || model.member("dev").unwrap().state == AgentState::Working {
        assert!(!take(reply(&mut stream), &mut model).replaced);
    }

    watch(&mut stream, 6, PaneId::from_u64(999));
    let unknown = reply(&mut stream);
    assert_eq!((unknown.id, unknown.more), (6, false));
    assert!(unknown.outcome.unwrap_err().is(kind::GROUP_NOT_FOUND));
    condr_core::protocol::write_message(&mut stream, &ClientMessage::Cancel { id: 5 }).unwrap();
    let cancelled = reply(&mut stream);
    assert!((cancelled.id, cancelled.more) == (5, false) && cancelled.outcome.is_ok());

    watch(&mut stream, 7, crew.group);
    assert!(reply(&mut stream).more);
    let group = crew.group;
    crew.chats.close(group);
    let closed = reply(&mut stream);
    assert_eq!((closed.id, closed.more), (7, false));
    assert!(closed.outcome.unwrap_err().is(kind::PANE_NOT_FOUND));
}

/// A Role's menus are what the Agent's CLI offers, asked once.
#[test]
fn what_an_agent_offers_is_known_without_a_chat() {
    let mut crew = Crew::new("group-offer");
    let query = ChatOfferQuery {
        agent: AgentKind::Claude,
    };
    let offer: ChatOffer = call!(crew.chats.client, GetChatOffer(query)).unwrap();
    assert!(offer.abilities.steer);
    let asked = crew.chats.lines("pids").len();
    assert_eq!(asked, 1);
    let process = crew.chats.lines("pids").pop().unwrap().parse().unwrap();
    until(|| ProcessIdentity::of(process).is_none());
    assert_eq!(
        call!(crew.chats.client, GetChatOffer(query)).unwrap(),
        offer
    );
    assert_eq!(crew.chats.lines("pids").len(), asked);
    let none = ChatOfferQuery {
        agent: AgentKind::Copilot,
    };
    assert!(call!(crew.chats.client, GetChatOffer(none)).is_err());
}

/// A group chat's message names files as a Chat's does, and is written in no Chat.
#[test]
fn a_groups_message_finds_the_workspaces_files() {
    let mut crew = Crew::new("group-files");
    let root = crew
        .bootstrap()
        .snapshot
        .root_paths()
        .next()
        .unwrap()
        .to_owned();
    std::fs::write(root.join("lexer.rs"), "").unwrap();
    let query = ChatFileQuery {
        pane: crew.group,
        query: "lexer".into(),
    };
    let found = call!(crew.chats.client, SearchChatFiles(query)).unwrap();
    assert_eq!(found[0].path.as_str(), "lexer.rs");
}

/// The Session keeps who is in the group, so a group whose record is gone opens again.
#[test]
fn a_group_the_store_lost_opens_empty_with_its_members() {
    let crew = Crew::new("group-lost");
    let mut state = crew.chats.fixture.handle.state.lock().unwrap();
    let before = state.session.pane(crew.group).unwrap().group().cloned();
    let before: GroupContent = before.unwrap();
    state.groups = Default::default();
    state.restore_groups(
        Default::default(),
        #[cfg(feature = "store")]
        None,
    );
    drop(state);
    let now = crew.state();
    assert_eq!(now.team, "pair");
    assert_eq!(now.paused, None);
    let names = |members: &[condr_core::GroupMember]| -> Vec<(String, PaneId)> {
        members.iter().map(|m| (m.name.clone(), m.pane())).collect()
    };
    let members: Vec<_> = now
        .members
        .iter()
        .map(|m| (m.name.clone(), m.pane))
        .collect();
    assert_eq!(members, names(&before.members));
}
