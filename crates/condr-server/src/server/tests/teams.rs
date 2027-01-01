//! The Server's Teams (ADR 0082), on the lock. Their group chats are in `chats::groups`, and
//! from the command on in `tests/chats/groups.rs`.

use super::*;
use condr_core::protocol::{Failure, TeamRequest, TeamResponse, kind};
use condr_core::{AgentKind, Role, RoleSettings, Team};

pub(super) fn team(name: &str) -> Team {
    let role = |name: &str, agent, leader| Role {
        name: name.into(),
        agent,
        description: format!("{name}s"),
        prompt: format!("You are the {name}."),
        leader,
        settings: RoleSettings::default(),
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
