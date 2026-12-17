//! A Team run's Start and AddMember against a real Server and shells (ADR 0082), with
//! stand-ins for the Agents on its PATH: what each refusal answers, and that a failure
//! before the Agent's command is typed closes what the request opened and records nothing.

use super::super::launch::{Fixture, agent_args, wait_for_session};
use super::*;
use condr_core::TabId;
use condr_core::agent_discovery::AgentInstallation;
use condr_core::protocol::{TeamMemberStarted, TeamStart};

fn set_pair(connection: &mut ClientConnection) {
    let set = connection.team(TeamRequest::SetTeam(team("pair"))).unwrap();
    assert!(matches!(set, Ok(TeamResponse::SetTeam(_))), "{set:?}");
}

fn start_pair(
    connection: &mut ClientConnection,
    workspace: WorkspaceId,
) -> Result<TeamResponse, Failure> {
    connection
        .team(TeamRequest::StartTeam(TeamStart {
            team: "pair".into(),
            workspace: Some(workspace),
            message: Some("build the parser".into()),
            caller: None,
        }))
        .unwrap()
}

fn add_dev(
    connection: &mut ClientConnection,
    workspace: WorkspaceId,
) -> Result<TeamResponse, Failure> {
    connection
        .team(TeamRequest::ActOnTeamRun(TeamRunRequest {
            target: RunTarget::Workspace(workspace),
            caller: None,
            action: RunAction::AddMember {
                role: "dev".into(),
                message: Some("write the tests".into()),
            },
        }))
        .unwrap()
}

fn status(
    connection: &mut ClientConnection,
    workspace: WorkspaceId,
) -> Result<TeamResponse, Failure> {
    connection
        .team(TeamRequest::ActOnTeamRun(TeamRunRequest {
            target: RunTarget::Workspace(workspace),
            caller: None,
            action: RunAction::Status,
        }))
        .unwrap()
}

/// The run, its Tab and the Member's name and Pane a Start or AddMember answered.
fn member(answer: Result<TeamResponse, Failure>) -> (TeamRunId, TabId, String, PaneId) {
    match answer {
        Ok(
            TeamResponse::StartTeam(TeamMemberStarted {
                run, tab, member, ..
            })
            | TeamResponse::ActOnTeamRun(TeamRunResponse::Member(TeamMemberStarted {
                run,
                tab,
                member,
                ..
            })),
        ) => (run, tab, member.name, member.pane),
        other => panic!("{other:?}"),
    }
}

/// A Workspace on a folder of the fixture's own, with the one Tab it opens with.
fn notes(fixture: &Fixture, connection: &mut ClientConnection) -> WorkspaceId {
    let folder = fixture.root.join("notes");
    std::fs::create_dir_all(&folder).unwrap();
    fixture.workspace(connection, &folder)
}

fn tabs(fixture: &Fixture, workspace: WorkspaceId) -> usize {
    fixture.session().workspace(workspace).unwrap().tabs().len()
}

fn panes(fixture: &Fixture, tab: TabId) -> usize {
    fixture.session().tab(tab).unwrap().panes().len()
}

fn shells_busy(fixture: &Fixture, busy: bool) {
    let mut state = fixture.handle.state.lock().unwrap();
    state.launch_hooks.shells_busy = busy;
    // A busy shell fails at once rather than in 30 seconds; a ready one has its time.
    state.launch_hooks.shell_ready_timeout = busy.then_some(Duration::from_millis(300));
}

/// ADR 0082: a Leader whose Agent is not on the PATH is refused before any Tab opens, and
/// the Workspace may start a run again.
#[test]
fn a_team_start_without_its_agent_opens_nothing() {
    let fixture = Fixture::new("team-unavailable");
    fixture.agents(Vec::new());
    let mut connection = fixture.connect();
    let workspace = notes(&fixture, &mut connection);
    set_pair(&mut connection);

    for _ in 0..2 {
        let refused = start_pair(&mut connection, workspace).unwrap_err();
        assert_eq!(refused.kind, kind::AGENT_UNAVAILABLE, "{refused:?}");
    }
    assert_eq!(tabs(&fixture, workspace), 1);
    assert_eq!(
        status(&mut connection, workspace).unwrap_err().kind,
        kind::NO_TEAM_RUN
    );
}

/// ADR 0082, ADR 0068: a Brief path an npm `.cmd` shim would refuse fails the Start once
/// its Tab is open and its Brief written; the Tab closes, the Brief goes and no run is
/// recorded.
#[test]
fn a_brief_path_a_cmd_shim_refuses_closes_the_leaders_tab() {
    let fixture = Fixture::in_data("team-shim", "R&D (100%)");
    fixture.agents(vec![AgentInstallation {
        kind: AgentKind::Claude,
        executable: fixture.root.join("claude.cmd"),
    }]);
    let mut connection = fixture.connect();
    let workspace = notes(&fixture, &mut connection);
    set_pair(&mut connection);

    let refused = start_pair(&mut connection, workspace).unwrap_err();
    assert_eq!(refused.kind, kind::UNSUPPORTED_PATH, "{refused:?}");
    assert!(refused.message.contains(".cmd shim"), "{refused:?}");
    assert_eq!(tabs(&fixture, workspace), 1, "the Leader's Tab closed");
    assert!(
        std::fs::read_dir(fixture.root.join("R&D (100%)/team-runs"))
            .map_or(true, |mut runs| runs.next().is_none()),
        "the Brief it wrote goes with the run"
    );
    assert_eq!(
        status(&mut connection, workspace).unwrap_err().kind,
        kind::NO_TEAM_RUN
    );
}

/// ADR 0082: a shell that never reaches its prompt fails the Start or the AddMember before
/// the commit point, closing the Tab or the Pane it opened; once the shells answer, the
/// run starts, and a Member's name never takes a number a failed one took.
#[test]
fn a_shell_not_ready_undoes_a_start_and_an_added_member() {
    let fixture = Fixture::new("team-shell");
    let leader_args = fixture.agent(AgentKind::Claude, "claude");
    let mut connection = fixture.connect();
    let workspace = notes(&fixture, &mut connection);
    set_pair(&mut connection);

    shells_busy(&fixture, true);
    let refused = start_pair(&mut connection, workspace).unwrap_err();
    assert_eq!(refused.kind, kind::SHELL_NOT_READY, "{refused:?}");
    assert_eq!(tabs(&fixture, workspace), 1, "the Leader's Tab closed");
    assert_eq!(
        status(&mut connection, workspace).unwrap_err().kind,
        kind::NO_TEAM_RUN
    );

    shells_busy(&fixture, false);
    let (run, tab, leader, _) = member(start_pair(&mut connection, workspace));
    assert_eq!(leader, "lead-1");
    let brief = fixture.root.join(format!("data/team-runs/{run}/lead-1.md"));
    assert!(
        std::fs::read_to_string(&brief)
            .unwrap()
            .contains("build the parser")
    );
    assert_eq!(
        agent_args(&leader_args).last().unwrap(),
        &format!(
            "Read {} first: it says your task, your team and your role.",
            brief.display()
        )
    );
    let beside_leader = panes(&fixture, tab);

    // The dev's Agent is not on the PATH: refused before any Pane opens.
    assert_eq!(
        add_dev(&mut connection, workspace).unwrap_err().kind,
        kind::AGENT_UNAVAILABLE
    );
    assert_eq!(panes(&fixture, tab), beside_leader);

    let dev_args = fixture.agent(AgentKind::Codex, "codex");
    shells_busy(&fixture, true);
    assert_eq!(
        add_dev(&mut connection, workspace).unwrap_err().kind,
        kind::SHELL_NOT_READY
    );
    assert_eq!(
        panes(&fixture, tab),
        beside_leader,
        "the Member's Pane closed"
    );
    assert!(
        !fixture
            .root
            .join(format!("data/team-runs/{run}/dev-2.md"))
            .exists(),
        "the Brief it wrote goes, though the run's directory stays"
    );

    shells_busy(&fixture, false);
    let (_, dev_tab, dev, _) = member(add_dev(&mut connection, workspace));
    assert_eq!(dev, "dev-3", "the numbers the failed ones took stay unused");
    assert_eq!(dev_tab, tab);
    assert_eq!(panes(&fixture, tab), beside_leader + 1);
    assert!(
        agent_args(&dev_args)
            .last()
            .unwrap()
            .contains(&format!("team-runs/{run}/dev-3.md"))
    );
}

/// ADR 0082: a failed Start closes the Tab it opened only while the Workspace keeps another:
/// with the person's own Tabs closed meanwhile, closing it would close their Workspace.
#[test]
fn a_failed_team_start_never_closes_the_workspace_by_its_last_tab() {
    let fixture = Fixture::new("team-last-tab");
    fixture.agent(AgentKind::Claude, "claude");
    let mut connection = fixture.connect();
    let workspace = notes(&fixture, &mut connection);
    let own = fixture.session().workspace(workspace).unwrap().tabs()[0].id();
    set_pair(&mut connection);
    {
        // Long enough to close the person's Tab while the Start waits.
        let mut state = fixture.handle.state.lock().unwrap();
        state.launch_hooks.shells_busy = true;
        state.launch_hooks.shell_ready_timeout = Some(Duration::from_secs(3));
    }

    let mut person = fixture.connect();
    let server_id = connection.overview().server_id;
    let mut stream = connection.into_stream();
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Team {
            server_id,
            request_id: 1,
            command: TeamRequest::StartTeam(TeamStart {
                team: "pair".into(),
                workspace: Some(workspace),
                message: None,
                caller: None,
            }),
        },
    )
    .unwrap();
    wait_for_session(&fixture, |session| {
        session.workspace(workspace).unwrap().tabs().len() == 2
    });
    assert!(matches!(
        person
            .layout(LayoutCommand::CloseTab { tab_id: own })
            .unwrap(),
        Ok(LayoutResult::Changed)
    ));
    let answer = loop {
        match read_server(&mut stream) {
            ServerMessage::Team { result, .. } => break result,
            _ => continue,
        }
    };
    assert_eq!(answer.unwrap_err().kind, kind::SHELL_NOT_READY);
    assert_eq!(
        fixture
            .session()
            .workspace(workspace)
            .map(|workspace| workspace.tabs().len()),
        Some(1),
        "the Workspace stays, with the Tab the Start opened"
    );
}

/// ADR 0082: a Server that stops while a Start waits for its shell answers that it stops,
/// and the Tab the Start opened closes with it.
#[test]
fn a_server_stopped_mid_team_start_closes_its_tab() {
    let mut fixture = Fixture::new("team-stopped");
    fixture.agent(AgentKind::Claude, "claude");
    let mut connection = fixture.connect();
    let workspace = notes(&fixture, &mut connection);
    set_pair(&mut connection);
    // The new shell never looks ready, so the Start waits until the Server stops.
    fixture
        .handle
        .state
        .lock()
        .unwrap()
        .launch_hooks
        .shells_busy = true;

    let server_id = connection.overview().server_id;
    let mut stream = connection.into_stream();
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Team {
            server_id,
            request_id: 1,
            command: TeamRequest::StartTeam(TeamStart {
                team: "pair".into(),
                workspace: Some(workspace),
                message: None,
                caller: None,
            }),
        },
    )
    .unwrap();
    wait_for_session(&fixture, |session| {
        session.workspace(workspace).unwrap().tabs().len() == 2
    });

    fixture.handle.stop();
    fixture.thread.take().unwrap().join().unwrap().unwrap();
    let answer = loop {
        match read_server(&mut stream) {
            ServerMessage::Team { result, .. } => break result,
            _ => continue,
        }
    };
    assert_eq!(answer.unwrap_err().kind, kind::SERVER_STOPPING);
    assert_eq!(tabs(&fixture, workspace), 1, "the Leader's Tab closed");
}
