//! The Server's Teams and their runs (ADR 0082), on the lock: the Teams kept, which run a
//! command means, who may lead, where messages wait, and how Panes leaving end a run.
//! Starting Agents runs against real shells in `start`, and from the CLI to delivery in
//! `tests/team_cli.rs`.

use super::*;
use condr_core::protocol::{
    Failure, TeamRequest, TeamResponse, TeamRunRequest, TeamRunResponse, TeamSent, kind,
};
use condr_core::{
    AgentKind, DeliveryState, MemberRecord, Role, RunAction, RunTarget, Team, TeamLogEvent,
    TeamRunId, TeamRunRecord,
};

pub(super) fn team(name: &str) -> Team {
    let role = |name: &str, agent, leader| Role {
        name: name.into(),
        agent,
        description: format!("{name}s"),
        prompt: format!("You are the {name}."),
        leader,
    };
    Team {
        id: None,
        name: name.into(),
        description: "a lead and its hands".into(),
        max_members: 8,
        roles: vec![
            role("lead", AgentKind::Claude, true),
            role("dev", AgentKind::Codex, false),
        ],
    }
}

pub(super) fn act(
    state: &mut RuntimeState,
    request: TeamRunRequest,
) -> Result<TeamRunResponse, Failure> {
    let mut closing = Vec::new();
    let result = state.act_on_team_run(request, &mut closing);
    // As `teams::serve` closes them, off the lock.
    for pane_id in closing {
        apply_layout_command(state, LayoutCommand::ClosePane { pane_id }).unwrap();
    }
    result
}

fn code<T: std::fmt::Debug>(result: Result<T, Failure>) -> String {
    result.expect_err("refused").kind
}

fn set(state: &mut RuntimeState, team: Team) -> Team {
    state.set_team(team).unwrap()
}

/// ADR 0082: a Team is kept by name, its rules checked, listed without prompts, replaced
/// by its id and deleted.
#[test]
fn teams_are_kept_by_name_under_their_rules() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let full = set(&mut state, team("全栈小队"));
    let id = full.id.expect("the Server gives it an id");
    set(&mut state, team("a review pair"));

    let teams = state.list_teams().unwrap();
    assert_eq!(
        teams
            .iter()
            .map(|team| team.name.as_str())
            .collect::<Vec<_>>(),
        ["a review pair", "全栈小队"]
    );
    assert!(
        teams
            .iter()
            .flat_map(|team| &team.roles)
            .all(|role| role.prompt.is_empty())
    );
    assert_eq!(state.get_team("全栈小队").unwrap(), full);
    assert_eq!(code(state.set_team(team("全栈小队"))), kind::NAME_TAKEN);
    let mut leaderless = team("x");
    leaderless.roles[0].leader = false;
    assert_eq!(code(state.set_team(leaderless)), kind::INVALID_TEAM);

    let mut renamed = full;
    renamed.name = "full stack".into();
    renamed.max_members = 3;
    assert_eq!(set(&mut state, renamed.clone()).id, Some(id));
    assert_eq!(code(state.get_team("全栈小队")), kind::TEAM_NOT_FOUND);
    state.delete_team("full stack").unwrap();
    assert_eq!(code(state.delete_team("full stack")), kind::TEAM_NOT_FOUND);
}

/// A Workspace with one Tab of four Panes: the Leader's, two Members' and the requester's.
fn workspace_of_four(state: &mut RuntimeState) -> (WorkspaceId, [PaneId; 4]) {
    let workspace = state.session.create_workspace(empty_root()).unwrap();
    let first = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let mut panes = [first; 4];
    for pane in panes.iter_mut().skip(1) {
        *pane = state
            .session
            .split_pane(first, condr_core::SplitDirection::Horizontal, 0.5)
            .unwrap();
    }
    (workspace, panes)
}

const RUN: TeamRunId = TeamRunId::from_u128(42);

/// Puts a run of `lead-1`, `dev-1` and `dev-2` in place, the fourth Pane its requester.
fn run_in(state: &mut RuntimeState, workspace: WorkspaceId, panes: [PaneId; 4]) {
    let mut team = team("pair");
    team.id = Some(condr_core::TeamId::from_u128(1));
    let member = |name: &str, role: &str, pane| MemberRecord {
        name: name.into(),
        role: role.into(),
        pane,
        queue: Vec::new(),
    };
    state.teams.as_mut().unwrap().insert_run(TeamRunRecord {
        id: RUN,
        team,
        workspace,
        task: None,
        requester: Some(panes[3]),
        members: vec![
            member("lead-1", "lead", panes[0]),
            member("dev-1", "dev", panes[1]),
            member("dev-2", "dev", panes[2]),
        ],
        log: Vec::new(),
        ended: false,
        numbers: [("lead".to_owned(), 1), ("dev".to_owned(), 2)].into(),
        requester_queue: Vec::new(),
        tabs: Vec::new(),
    });
}

fn run_command(
    state: &mut RuntimeState,
    caller: Option<PaneId>,
    action: RunAction,
) -> Result<TeamRunResponse, Failure> {
    act(
        state,
        TeamRunRequest {
            target: RunTarget::Caller,
            caller,
            action,
        },
    )
}

fn send(
    state: &mut RuntimeState,
    caller: Option<PaneId>,
    to: &str,
) -> Result<TeamRunResponse, Failure> {
    run_command(
        state,
        caller,
        RunAction::Send {
            to: to.into(),
            message: format!("for {to}"),
        },
    )
}

fn record(state: &RuntimeState) -> &TeamRunRecord {
    state.teams.as_ref().unwrap().run(RUN).unwrap()
}

/// The recipients of the log's messages that still wait, by message.
fn waiting(state: &RuntimeState) -> Vec<Vec<String>> {
    record(state)
        .log
        .iter()
        .filter_map(|entry| match &entry.event {
            TeamLogEvent::Message(message) => Some(
                message
                    .deliveries
                    .iter()
                    .filter(|delivery| delivery.state == DeliveryState::Waiting)
                    .map(|delivery| delivery.recipient.clone())
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

/// ADR 0082: a command means the run named, else the Workspace's, else the caller's; a
/// message to a Role reaches every other Member of it and waits while no Agent is at its
/// prompt; names a run lacks are refused; one from outside any Pane is the user's.
#[test]
fn commands_find_their_run_and_messages_wait_for_their_recipients() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let (workspace, panes) = workspace_of_four(&mut state);
    run_in(&mut state, workspace, panes);

    for target in [RunTarget::Run(RUN), RunTarget::Workspace(workspace)] {
        assert!(matches!(
            act(
                &mut state,
                TeamRunRequest {
                    target,
                    caller: None,
                    action: RunAction::Status,
                },
            ),
            Ok(TeamRunResponse::Run(status)) if status.id == RUN
        ));
    }
    assert_eq!(
        code(run_command(&mut state, None, RunAction::Status)),
        kind::NO_TEAM_RUN,
        "outside a Pane, a run is named"
    );

    match send(&mut state, Some(panes[0]), "dev").unwrap() {
        TeamRunResponse::Sent(TeamSent { recipients, .. }) => {
            assert_eq!(recipients, ["dev-1", "dev-2"])
        }
        other => panic!("{other:?}"),
    }
    match send(&mut state, Some(panes[1]), "dev").unwrap() {
        TeamRunResponse::Sent(TeamSent { recipients, .. }) => {
            assert_eq!(recipients, ["dev-2"], "not itself")
        }
        other => panic!("{other:?}"),
    }
    send(&mut state, Some(panes[2]), "leader").unwrap();
    send(&mut state, Some(panes[0]), "requester").unwrap();
    send(&mut state, Some(panes[3]), "leader").unwrap();
    // From outside any Pane, the GUI's way: the user's.
    act(
        &mut state,
        TeamRunRequest {
            target: RunTarget::Run(RUN),
            caller: None,
            action: RunAction::Send {
                to: "leader".into(),
                message: "carry on".into(),
            },
        },
    )
    .unwrap();
    for unknown in ["dev-9", "reviewer"] {
        assert_eq!(
            code(send(&mut state, Some(panes[0]), unknown)),
            kind::MEMBER_NOT_FOUND
        );
    }
    assert_eq!(
        code(run_command(
            &mut state,
            Some(panes[0]),
            RunAction::Send {
                to: "dev".into(),
                message: "a bell\u{7}".into(),
            },
        )),
        kind::INVALID_MESSAGE
    );

    assert_eq!(
        waiting(&state),
        [
            vec!["dev-1".to_owned(), "dev-2".to_owned()],
            vec!["dev-2".to_owned()],
            vec!["lead-1".to_owned()],
            vec!["requester".to_owned()],
            vec!["lead-1".to_owned()],
            vec!["lead-1".to_owned()],
        ],
        "no Agent is at its prompt, so everything waits"
    );
    let froms = record(&state)
        .log
        .iter()
        .filter_map(|entry| match &entry.event {
            TeamLogEvent::Message(message) => Some(message.from.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(
        froms,
        ["lead-1", "dev-1", "dev-2", "lead-1", "requester", "user"]
    );
    match run_command(&mut state, Some(panes[3]), RunAction::Status).unwrap() {
        TeamRunResponse::Run(status) => assert_eq!(
            status
                .members
                .iter()
                .map(|member| (member.name.as_str(), member.leader, member.queued))
                .collect::<Vec<_>>(),
            [
                ("lead-1", true, 3),
                ("dev-1", false, 1),
                ("dev-2", false, 2)
            ]
        ),
        other => panic!("{other:?}"),
    }
}

/// ADR 0082: only the Leader, or someone who is no Member, changes who is in a run; the
/// Leader is never removed but stops the run, which closes Members' Panes only when asked.
#[test]
fn only_the_leader_or_an_outsider_changes_the_run() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let (workspace, panes) = workspace_of_four(&mut state);
    run_in(&mut state, workspace, panes);
    let remove = |member: &str| RunAction::RemoveMember {
        member: member.into(),
    };

    assert_eq!(
        code(run_command(&mut state, Some(panes[1]), remove("dev-2"))),
        kind::NOT_ALLOWED
    );
    assert_eq!(
        code(run_command(
            &mut state,
            Some(panes[1]),
            RunAction::Stop {
                close_members: false
            }
        )),
        kind::NOT_ALLOWED
    );
    assert_eq!(
        code(run_command(&mut state, Some(panes[0]), remove("lead-1"))),
        kind::NOT_ALLOWED
    );
    run_command(&mut state, Some(panes[3]), remove("dev-2")).unwrap();
    assert!(state.session.pane(panes[2]).is_none(), "its Pane closed");
    assert_eq!(
        record(&state)
            .members
            .iter()
            .map(|m| m.name.as_str())
            .collect::<Vec<_>>(),
        ["lead-1", "dev-1"]
    );

    run_command(
        &mut state,
        Some(panes[0]),
        RunAction::Stop {
            close_members: true,
        },
    )
    .unwrap();
    assert!(record(&state).ended);
    assert!(state.session.pane(panes[0]).is_some(), "never the Leader's");
    assert!(state.session.pane(panes[1]).is_none());
    assert_eq!(
        code(send(&mut state, Some(panes[0]), "leader")),
        kind::TEAM_RUN_ENDED
    );
}

/// A stopping Server closes no Team's Panes, as it closes none a Client asks it to, and
/// leaves the run as it was.
#[test]
fn a_stopping_server_closes_no_members() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let (workspace, panes) = workspace_of_four(&mut state);
    run_in(&mut state, workspace, panes);
    let server_id = state.server_id;
    let state = Arc::new(Mutex::new(state));
    let lifecycle = Arc::new(ServerLifecycle::default());
    lifecycle.begin_stop();
    let (outbound, receiver) = ClientWriter::channel();
    let requester = Requester {
        client_id: 1,
        state: Arc::clone(&state),
        lifecycle: Arc::clone(&lifecycle),
        layouts: ClientLayouts::new(1, Arc::clone(&state), lifecycle, outbound.clone()),
        replies: Arc::new(outbound.clone()),
        outbound,
        may_administer: true,
        peer_key: None,
        stops_server: AtomicBool::new(false),
    };

    for action in [
        RunAction::RemoveMember {
            member: "dev-1".into(),
        },
        RunAction::Stop {
            close_members: true,
        },
    ] {
        // As a 0.3.3 Client asks, whose answer is the flat one the test reads back.
        let flat = ClientMessage::Team {
            server_id,
            request_id: 1,
            command: TeamRequest::ActOnTeamRun(TeamRunRequest {
                target: RunTarget::Caller,
                caller: Some(panes[0]),
                action,
            }),
        };
        let Ok(call) = condr_core::protocol::compat::accept(flat, &requester.replies) else {
            panic!("a flat Team request is a Call");
        };
        assert!(!crate::server::calls::serve(&requester, call));
        let Some(ClientWriteItem::Reliable(reply)) = receiver.recv() else {
            panic!("a Team request is answered");
        };
        let ServerMessage::Team { result, .. } =
            condr_core::protocol::read_message(&mut std::io::Cursor::new(reply)).unwrap()
        else {
            panic!("a Team reply");
        };
        assert_eq!(code(result), kind::SERVER_STOPPING);
    }
    let state = state.lock().unwrap();
    assert!(panes.iter().all(|pane| state.session.pane(*pane).is_some()));
    assert!(!record(&state).ended);
}

/// ADR 0082: a Member's Pane closing takes it out and leaves what waited for it
/// undelivered; the Leader's ends the run; a Workspace closing forgets a run without a
/// Task.
#[test]
fn panes_and_workspaces_closing_end_what_they_held() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let (workspace, panes) = workspace_of_four(&mut state);
    run_in(&mut state, workspace, panes);
    send(&mut state, Some(panes[0]), "dev").unwrap();
    send(&mut state, Some(panes[3]), "leader").unwrap();

    let close = |state: &mut RuntimeState, pane_id| {
        let effect = apply_layout_command(state, LayoutCommand::ClosePane { pane_id }).unwrap();
        state.publish_background(effect.event);
    };
    close(&mut state, panes[1]);
    let run = record(&state);
    assert!(!run.ended);
    assert!(
        matches!(&run.log.last().unwrap().event, TeamLogEvent::Left { member } if member == "dev-1")
    );
    assert_eq!(
        waiting(&state),
        [vec!["dev-2".to_owned()], vec!["lead-1".to_owned()]]
    );

    close(&mut state, panes[0]);
    let run = record(&state);
    assert!(run.ended);
    assert!(matches!(run.log.last().unwrap().event, TeamLogEvent::Ended));
    assert_eq!(waiting(&state), [Vec::<String>::new(), Vec::new()]);

    let effect = apply_layout_command(
        &mut state,
        LayoutCommand::CloseWorkspace {
            workspace_id: workspace,
        },
    )
    .unwrap();
    state.publish_background(effect.event);
    assert!(state.teams.as_ref().unwrap().run(RUN).is_none());
}

/// A Client's connection outlives its Team requests, as it outlives any other request.
#[cfg(feature = "store")]
#[test]
fn a_connection_outlives_its_team_requests() {
    let (handle, endpoint, thread) = start();
    let mut client = ClientConnection::connect_overview(&endpoint, "test").unwrap();
    for _ in 0..3 {
        assert!(matches!(
            client.team(TeamRequest::ListTeams(())).unwrap(),
            Ok(TeamResponse::ListTeams(_))
        ));
    }
    handle.stop();
    thread.join().unwrap().unwrap();
}

/// ADR 0082: a Server without Teams, as an older one, leaves `TeamService` out of its
/// Welcome and fails a Team Call as `unsupported`; a 0.3.3 Client's flat request still
/// hears the frozen `UNSUPPORTED_REQUEST`.
#[test]
fn a_server_without_teams_answers_as_an_older_one() {
    let (handle, endpoint, thread) = start();
    handle.state.lock().unwrap().teams = None;
    let (_, welcome) = ClientConnection::welcome(endpoint.connect().unwrap(), "old").unwrap();
    assert!(!welcome.methods.is_empty());
    assert!(
        welcome
            .methods
            .iter()
            .all(|method| !method.contains("TeamService"))
    );
    let mut connection = ClientConnection::connect_overview(&endpoint, "old").unwrap();
    let refused = connection.team(TeamRequest::ListTeams(())).unwrap();
    assert_eq!(refused, Err(Failure::unsupported()));

    let server_id = connection.overview().server_id;
    let mut stream = connection.into_stream();
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Team {
            server_id,
            request_id: 1,
            command: TeamRequest::ListTeams(()),
        },
    )
    .unwrap();
    let refused = loop {
        if let ServerMessage::Error { message } = read_server(&mut stream) {
            break message;
        }
    };
    assert_eq!(refused, condr_core::protocol::UNSUPPORTED_REQUEST);
    handle.stop();
    thread.join().unwrap().unwrap();
}

#[cfg(unix)]
mod start;
