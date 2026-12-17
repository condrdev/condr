//! The Experts page and the Team log viewer (ADR 0082): a Device's Teams as cards, a Team
//! read-only and in its form, the template, Start, an older Server, and a Team run's log.

use super::tasks::{answered, capture};
use super::*;
use crate::app::experts::Shown;
use condr_core::protocol::{
    Answer, Call, Failure, Request, TeamMemberStarted, TeamRequest, TeamResponse, TeamStart,
    WorkspaceQuery, kind,
};
use condr_core::{
    Delivery, DeliveryState, MemberStatus, Role, Team, TeamLogEntry, TeamLogEvent, TeamLogUpdate,
    TeamMessage, TeamRunId, TeamRunStatus, Viewer,
};

fn experts_gui(
    cx: &mut TestAppContext,
) -> (
    Entity<Condr>,
    &mut VisualTestContext,
    TestServer,
    ClientConnection,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (server, endpoint) = start_server();
    let cli = ClientConnection::connect_overview(&endpoint, "cli").unwrap();
    let (view, window, server) = connected_condr_with(cx, server, endpoint);
    (view, window, server, cli)
}

fn draw(window: &mut VisualTestContext) {
    window.update(|window, cx| _ = window.draw(cx));
}

/// Waits for the Server's answer to watching `workspace`'s Team log, an empty reset, so
/// it cannot land after a test's own updates and wipe them.
fn wait_for_the_watched_log(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    workspace: WorkspaceId,
) {
    assert!(wait_until(window, |window| {
        draw(window);
        window.read(|app| {
            view.read(app)
                .connection(1)
                .is_some_and(|connection| connection.device_teams.logs.contains_key(&workspace))
        }) && window.debug_bounds("team-log-empty").is_some()
    }));
}

/// The Server's update to the Workspace's Team log watch, made by hand.
fn team_log(window: &mut VisualTestContext, view: &Entity<Condr>, update: TeamLogUpdate) {
    let workspace_id = update.workspace;
    let id = window.read(|app| {
        view.read(app).connection(1).unwrap().device_teams.watches[&workspace_id].unwrap()
    });
    answered(
        window,
        view,
        Answer::WatchTeamLog {
            id,
            request: WorkspaceQuery { workspace_id },
            outcome: Ok(update),
        },
    );
}

fn click(window: &mut VisualTestContext, selector: &'static str) {
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    draw(window);
}

/// Waits for `selector` to be drawn, then clicks it.
fn click_when_drawn(window: &mut VisualTestContext, selector: &'static str) {
    assert!(
        wait_until(window, |window| {
            draw(window);
            window.debug_bounds(selector).is_some()
        }),
        "{selector} is drawn"
    );
    click(window, selector);
}

fn page(window: &mut VisualTestContext, view: &Entity<Condr>) -> ContentPage {
    window.read(|app| view.read(app).main_view().page)
}

fn shown(window: &mut VisualTestContext, view: &Entity<Condr>) -> Option<Shown> {
    window.read(|app| view.read(app).experts.shown.clone())
}

fn editing(window: &mut VisualTestContext, view: &Entity<Condr>) -> bool {
    window.read(|app| view.read(app).experts.form.is_some())
}

fn has_dialog(window: &mut VisualTestContext) -> bool {
    window.update(|window, cx| window.has_active_dialog(cx))
}

fn pair() -> Team {
    let role = |name: &str, agent, leader| Role {
        name: name.into(),
        agent,
        description: format!("{name}s"),
        prompt: format!("You are the {name}."),
        leader,
    };
    Team {
        id: None,
        name: "pair".into(),
        description: String::new(),
        max_members: 4,
        roles: vec![
            role("lead", AgentKind::Claude, true),
            role("dev", AgentKind::Codex, false),
        ],
    }
}

/// The Team named `name` as the Server keeps it, if it does.
fn kept(cli: &mut ClientConnection, name: &str) -> Option<Team> {
    match cli.team(TeamRequest::GetTeam(name.into())).unwrap() {
        Ok(TeamResponse::GetTeam(team)) => Some(team),
        _ => None,
    }
}

fn count_kept(cli: &mut ClientConnection) -> usize {
    match cli.team(TeamRequest::ListTeams(())).unwrap() {
        Ok(TeamResponse::ListTeams(teams)) => teams.len(),
        other => panic!("{other:?}"),
    }
}

/// ADR 0082: the sidebar's Experts row shows the Device's Teams as cards; a card shows its
/// Team read-only, Edit turns it into the form and Save back, a new Team breaking a rule
/// says so under its field and is not kept, leaving or cancelling with changes asks, and
/// Delete asks first.
#[test]
fn the_experts_page_keeps_a_devices_teams() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = experts_gui(&mut cx);
    let Ok(Ok(TeamResponse::SetTeam(_))) = cli.team(TeamRequest::SetTeam(pair())) else {
        panic!("the Server keeps Teams");
    };
    draw(window);

    click(window, "sidebar-experts");
    assert_eq!(page(window, &view), ContentPage::Experts);
    assert!(window.debug_bounds("experts-page").is_some());
    assert!(
        window.debug_bounds("experts-device").is_some(),
        "one Device has its Device menu too, as on the other pages"
    );
    assert!(window.debug_bounds("template-card").is_some());

    // A card shows its Team read-only: the Leader, then the Roles it brings in.
    click_when_drawn(window, "team-pair");
    assert_eq!(shown(window, &view), Some(Shown::Team("pair".into())));
    assert!(wait_until(window, |window| {
        draw(window);
        window.debug_bounds("team-role-dev").is_some()
    }));
    assert!(window.debug_bounds("team-role-lead").is_some());
    assert!(window.debug_bounds("team-form").is_none());

    // Edit, then Save: the Team shows again as kept.
    click(window, "experts-edit");
    assert!(window.debug_bounds("team-form").is_some());
    click(window, "team-form-name");
    window.simulate_input("!");
    click(window, "team-form-save");
    assert!(wait_until(window, |window| {
        draw(window);
        shown(window, &view) == Some(Shown::Team("pair!".into())) && !editing(window, &view)
    }));
    let renamed = kept(&mut cli, "pair!").expect("the change is kept");
    assert_eq!(renamed.roles, pair().roles, "prompts survive the form");

    // A new Team with a nameless Role says so under it, and nothing is kept.
    click(window, "experts-back");
    assert_eq!(shown(window, &view), None);
    click(window, "team-new");
    assert_eq!(shown(window, &view), Some(Shown::New));
    click(window, "team-form-name");
    window.simulate_input("review");
    click(window, "team-role-add");
    click(window, "team-form-save");
    assert!(window.debug_bounds("field-error").is_some());
    assert_eq!(count_kept(&mut cli), 1);
    click(window, "team-role-name-1");
    window.simulate_input("checker");
    click(window, "team-form-save");
    assert!(wait_until(window, |_| kept(&mut cli, "review").is_some()));
    let review = kept(&mut cli, "review").unwrap();
    // Each new Role, the blank Team's Leader too, starts on the first Agent installed.
    let first = window.read(|app| {
        let condr = view.read(app);
        let key = condr.experts.device.expect("the page's Device");
        crate::app::experts::form::first_agent(
            condr
                .connection(key)
                .and_then(|connection| connection.agents.available.as_deref()),
        )
    });
    assert_eq!(
        review
            .roles
            .iter()
            .map(|role| (role.name.as_str(), role.agent, role.leader))
            .collect::<Vec<_>>(),
        [("lead", first, true), ("checker", first, false)]
    );
    assert!(wait_until(window, |window| {
        shown(window, &view) == Some(Shown::Team("review".into())) && !editing(window, &view)
    }));

    // Cancel with changes asks, and Discard changes goes back to the Team.
    assert!(wait_until(window, |window| {
        draw(window);
        window.debug_bounds("team-role-checker").is_some()
    }));
    click(window, "experts-edit");
    click(window, "team-form-name");
    window.simulate_input(" two");
    click(window, "team-form-cancel");
    confirm_alert_dialog(window);
    assert!(!editing(window, &view));
    assert_eq!(shown(window, &view), Some(Shown::Team("review".into())));

    // Leaving with changes asks: Cancel stays, Discard goes.
    click(window, "experts-edit");
    click(window, "team-form-name");
    window.simulate_input(" two");
    click(window, "experts-back");
    assert!(has_dialog(window));
    click(window, "file-choice-cancel");
    assert!(editing(window, &view));
    click(window, "experts-back");
    click(window, "file-choice-discard");
    assert_eq!(shown(window, &view), None);
    assert!(!editing(window, &view));
    assert!(kept(&mut cli, "review two").is_none());

    // Delete asks, and the page shows the cards once the Team it showed is gone.
    click_when_drawn(window, "team-pair!");
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.delete_team("pair!".into(), window, cx))
    });
    confirm_alert_dialog(window);
    assert!(wait_until(window, |_| kept(&mut cli, "pair!").is_none()));
    assert!(wait_until(window, |window| shown(window, &view).is_none()));
    assert_eq!(count_kept(&mut cli), 1);

    // The page has no ✕: its row in the sidebar leaves it, as Tasks' does (ADR 0094).
    assert!(window.debug_bounds("experts-toolbar").is_some());
    click(window, "sidebar-experts");
    assert_eq!(page(window, &view), ContentPage::Workspace);
}

/// The template shows read-only, and Use template fills a new Team's form with it: a
/// Leader and three Roles, kept only on Save.
#[test]
fn the_template_makes_a_new_team() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = experts_gui(&mut cx);
    draw(window);
    click(window, "sidebar-experts");
    assert!(wait_until(window, |window| {
        draw(window);
        window.debug_bounds("experts-empty").is_some()
    }));

    click(window, "template-card");
    assert_eq!(shown(window, &view), Some(Shown::Template));
    assert!(window.debug_bounds("team-role-review").is_some());
    click(window, "experts-use-template");
    assert_eq!(shown(window, &view), Some(Shown::New));
    assert_eq!(count_kept(&mut cli), 0, "Use template keeps nothing yet");
    click(window, "team-form-save");
    let name = crate::app::experts::template().name;
    assert!(wait_until(window, |_| kept(&mut cli, &name).is_some()));
    let team = kept(&mut cli, &name).unwrap();
    assert_eq!(
        team.roles
            .iter()
            .map(|role| (role.name.as_str(), role.agent, role.leader))
            .collect::<Vec<_>>(),
        [
            ("lead", AgentKind::Claude, true),
            ("dev", AgentKind::Codex, false),
            ("review", AgentKind::Claude, false),
            ("test", AgentKind::Codex, false),
        ]
    );
}

/// Start asks the Server to start the Team in the Workspace the window shows, with what
/// was typed; a refusal stays under the Workspace, and a start shows the Leader's Tab.
#[test]
fn start_starts_a_team_in_a_workspace() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = experts_gui(&mut cx);
    let Ok(Ok(TeamResponse::SetTeam(_))) = cli.team(TeamRequest::SetTeam(pair())) else {
        panic!("the Server keeps Teams");
    };
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    assert!(wait_until(window, |window| {
        window.read(|app| view.read(app).presented().is_some())
    }));
    let (workspace, tab) = window.read(|app| {
        let (_, _, workspace, tab) = view.read(app).presented().unwrap();
        (workspace, tab)
    });
    let pane = window.read(|app| {
        view.read(app)
            .connection(1)
            .and_then(ServerConnection::session)
            .and_then(|session| session.workspace(workspace))
            .and_then(|workspace| workspace.tab(tab))
            .map(|tab| tab.panes()[0].id())
            .unwrap()
    });

    click(window, "sidebar-experts");
    click_when_drawn(window, "team-start-pair");
    assert!(has_dialog(window));
    assert_eq!(
        shown(window, &view),
        None,
        "a card's Start leaves the cards shown"
    );
    assert!(window.debug_bounds("team-start").is_some());
    let sent = capture(window, &view);
    click(window, "team-start-message");
    window.simulate_input("Fix the login page");
    click(window, "dialog-primary-action");
    let start = |message: ClientMessage| match message {
        ClientMessage::Call(Call {
            id,
            request: Request::Team(TeamRequest::StartTeam(start)),
            ..
        }) => Some((id, start)),
        _ => None,
    };
    let (id, request) = sent
        .try_iter()
        .find_map(start)
        .expect("Start asks the Server");
    assert_eq!(
        request,
        TeamStart {
            team: "pair".into(),
            workspace: Some(workspace),
            message: Some("Fix the login page".into()),
            caller: None,
        },
        "the Workspace the window shows, with what was typed"
    );
    assert!(has_dialog(window), "the answer closes it");

    answered(
        window,
        &view,
        Answer::StartTeam {
            id,
            request: request.clone(),
            outcome: Err(Failure::new(kind::TEAM_RUN_GOING, "a Team run is going")),
        },
    );
    assert!(has_dialog(window));
    assert!(window.debug_bounds("field-error").is_some());

    click(window, "dialog-primary-action");
    let (id, request) = sent.try_iter().find_map(start).expect("Start asks again");
    answered(
        window,
        &view,
        Answer::StartTeam {
            id,
            request,
            outcome: Ok(TeamMemberStarted {
                run: TeamRunId::from_u128(1),
                tab,
                member: member("lead-1", "lead", pane.as_u64(), AgentState::Idle, 0),
                warnings: Vec::new(),
            }),
        },
    );
    assert!(wait_until(window, |window| {
        !has_dialog(window) && page(window, &view) == ContentPage::Workspace
    }));
}

/// ADR 0082: a Server that predates Teams, or keeps none, fails the list as `unsupported`,
/// and the page says to update it rather than reporting an error.
#[test]
fn an_older_server_says_to_update_it() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _cli) = experts_gui(&mut cx);
    let sent = capture(window, &view);
    click(window, "sidebar-experts");
    let id = sent
        .try_iter()
        .find_map(|message| match message {
            ClientMessage::Call(Call {
                id,
                request: Request::Team(TeamRequest::ListTeams(())),
                ..
            }) => Some(id),
            _ => None,
        })
        .expect("the page asks for the Device's Teams");
    answered(
        window,
        &view,
        Answer::ListTeams {
            id,
            request: (),
            outcome: Err(Failure::unsupported()),
        },
    );
    assert!(window.read(|app| {
        view.read(app)
            .connection(1)
            .unwrap()
            .device_teams
            .unsupported
    }));
    assert!(window.debug_bounds("template-card").is_none());
}

fn member(name: &str, role: &str, pane: u64, state: AgentState, queued: u32) -> MemberStatus {
    MemberStatus {
        name: name.into(),
        role: role.into(),
        agent: AgentKind::Claude,
        pane: PaneId::from_u64(pane),
        leader: role == "lead",
        state,
        queued,
    }
}

/// ADR 0082: a Team log viewer watches its Workspace's Team log, shows a run's Members and
/// messages, folds a long one, and follows a delivery.
#[test]
fn the_team_log_viewer_follows_its_workspaces_run() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _cli) = experts_gui(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    assert!(wait_until(window, |window| {
        window.read(|app| view.read(app).presented().is_some())
    }));
    let (workspace, terminal_tab) = window.read(|app| {
        let (_, _, workspace, tab) = view.read(app).presented().unwrap();
        (workspace, tab)
    });
    let terminal = window.read(|app| {
        view.read(app)
            .connection(1)
            .and_then(ServerConnection::session)
            .and_then(|session| session.workspace(workspace))
            .and_then(|workspace| workspace.tab(terminal_tab))
            .map(|tab| tab.panes()[0].id())
            .unwrap()
    });
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::ShowViewer {
                workspace_id: workspace,
                viewer: Viewer::TeamLog,
            });
        });
    });
    wait_for_the_watched_log(window, &view, workspace);
    assert!(window.read(|app| {
        view.read(app)
            .connection(1)
            .unwrap()
            .device_teams
            .watches
            .get(&workspace)
            .is_some_and(Option::is_some)
    }));

    let run = TeamRunId::from_u128(7);
    let long = (1..=10)
        .map(|line| format!("line {line}"))
        .collect::<Vec<_>>();
    let message = |state| TeamLogEntry {
        id: 3,
        at: 1_700_000_000_000,
        event: TeamLogEvent::Message(TeamMessage {
            from: "dev-1".into(),
            to: "leader".into(),
            text: long.join("\n"),
            file: None,
            deliveries: vec![Delivery {
                recipient: "lead-1".into(),
                state,
            }],
        }),
    };
    let status = |queued| TeamRunStatus {
        id: run,
        team: "pair".into(),
        workspace,
        task: None,
        requester: None,
        members: vec![
            member(
                "lead-1",
                "lead",
                terminal.as_u64(),
                AgentState::Working,
                queued,
            ),
            member("dev-1", "dev", 6, AgentState::Idle, 0),
        ],
        ended: false,
    };
    team_log(
        window,
        &view,
        TeamLogUpdate {
            workspace,
            run: Some(status(1)),
            entries: vec![
                TeamLogEntry {
                    id: 1,
                    at: 1_700_000_000_000,
                    event: TeamLogEvent::Started {
                        team: "pair".into(),
                    },
                },
                TeamLogEntry {
                    id: 2,
                    at: 1_700_000_000_000,
                    event: TeamLogEvent::Joined {
                        member: "dev-1".into(),
                        role: "dev".into(),
                        pane: PaneId::from_u64(6),
                    },
                },
                message(DeliveryState::Waiting),
                // The user's, sent from outside any Pane.
                TeamLogEntry {
                    id: 4,
                    at: 1_700_000_000_000,
                    event: TeamLogEvent::Message(TeamMessage {
                        from: "user".into(),
                        to: "lead-1".into(),
                        text: "carry on".into(),
                        file: None,
                        deliveries: Vec::new(),
                    }),
                },
            ],
            reset: true,
        },
    );
    for drawn in [
        "team-log",
        "team-log-member-lead-1",
        "team-log-member-dev-1",
        "team-log-message-3",
        "team-log-delivery-3",
        "team-log-fold-3",
        "team-log-sender-4",
    ] {
        assert!(window.debug_bounds(drawn).is_some(), "{drawn}");
    }
    click(window, "team-log-fold-3");
    assert!(window.read(|app| {
        view.read(app)
            .team_log
            .unfolded
            .contains(&(1, workspace, 3))
    }));

    team_log(
        window,
        &view,
        TeamLogUpdate {
            workspace,
            run: Some(status(0)),
            entries: vec![message(DeliveryState::Delivered {
                at: 1_700_000_001_000,
            })],
            reset: false,
        },
    );
    let log = window.read(|app| {
        let connection = view.read(app).connection(1).unwrap();
        let log = &connection.device_teams.logs[&workspace];
        (log.entries.len(), log.entries[2].clone(), log.run.clone())
    });
    assert_eq!(log.0, 4, "a changed entry replaces its own");
    assert_eq!(
        log.1,
        message(DeliveryState::Delivered {
            at: 1_700_000_001_000
        })
    );
    assert_eq!(log.2.unwrap().members[0].queued, 0);

    // A Member's row goes to its Pane.
    assert_ne!(
        window.read(|app| view.read(app).presented().unwrap().3),
        terminal_tab
    );
    click(window, "team-log-member-lead-1");
    assert!(wait_until(window, |window| {
        window.read(|app| view.read(app).presented().unwrap().3) == terminal_tab
    }));
}

fn scroll_of(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    workspace: WorkspaceId,
) -> (f32, f32) {
    window.read(|app| {
        let scroll = &view.read(app).team_log.scroll[&(1, workspace)];
        (
            f32::from(-scroll.offset().y),
            f32::from(scroll.max_offset().y),
        )
    })
}

/// ADR 0082: a Team log at its bottom follows new messages; one scrolled up stays put.
#[test]
fn the_team_log_follows_new_messages_only_from_its_bottom() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _cli) = experts_gui(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    assert!(wait_until(window, |window| {
        window.read(|app| view.read(app).presented().is_some())
    }));
    let workspace = window.read(|app| view.read(app).presented().unwrap().2);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::ShowViewer {
                workspace_id: workspace,
                viewer: Viewer::TeamLog,
            });
        });
    });
    wait_for_the_watched_log(window, &view, workspace);
    let entry = |id: u64| TeamLogEntry {
        id,
        at: 1_700_000_000_000,
        event: TeamLogEvent::Message(TeamMessage {
            from: "dev-1".into(),
            to: "leader".into(),
            text: format!("message {id}"),
            file: None,
            deliveries: Vec::new(),
        }),
    };
    let run = TeamRunStatus {
        id: TeamRunId::from_u128(7),
        team: "pair".into(),
        workspace,
        task: None,
        requester: None,
        members: Vec::new(),
        ended: false,
    };
    let update = |entries: Vec<TeamLogEntry>, reset| TeamLogUpdate {
        workspace,
        run: Some(run.clone()),
        entries,
        reset,
    };
    team_log(window, &view, update((1..=80).map(entry).collect(), true));
    draw(window);
    let (offset, max) = scroll_of(window, &view, workspace);
    assert!(max > 0., "the log overflows its Pane");
    assert!(
        offset >= max - 4.,
        "it opens at the bottom: {offset} of {max}"
    );

    team_log(window, &view, update(vec![entry(81)], false));
    draw(window);
    let (offset, max) = scroll_of(window, &view, workspace);
    assert!(
        offset >= max - 4.,
        "it follows a new message: {offset} of {max}"
    );

    window.read(|app| {
        view.read(app).team_log.scroll[&(1, workspace)].set_offset(gpui_kit::point(px(0.), px(0.)))
    });
    team_log(window, &view, update(vec![entry(82)], false));
    draw(window);
    assert_eq!(
        scroll_of(window, &view, workspace).0,
        0.,
        "scrolled up, it stays put"
    );
}

/// The Device menu marks a Device not connected once it is disconnected, not while it
/// connects or reconnects, as the sidebar and Tasks' scope menu do (ADR 0094).
#[test]
fn the_device_menu_marks_a_device_not_connected_only_once_it_is_disconnected() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _cli) = experts_gui(&mut cx);
    click_when_drawn(window, "sidebar-experts");
    assert!(!device_menu_marks_not_connected(
        window,
        &view,
        "experts-device",
        ConnectionStatus::Connecting
    ));
    assert!(device_menu_marks_not_connected(
        window,
        &view,
        "experts-device",
        ConnectionStatus::Disconnected
    ));
}

/// Removing the Device the Experts page shows moves the page to another Device, as opening
/// the page would, rather than leaving it on none.
#[test]
fn removing_the_shown_device_moves_the_page_to_another() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _cli) = experts_gui(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let mut other = ServerConnection::new(
                2,
                "Other device".into(),
                Endpoint::local(std::env::temp_dir().join("condr-experts-other.sock")),
            );
            other.status = ConnectionStatus::Connected;
            this.connections.push(other);
        });
    });
    click(window, "sidebar-experts");
    assert_eq!(window.read(|app| view.read(app).experts.device), Some(1));
    window.update(|window, cx| view.update(cx, |this, cx| this.remove_server(1, window, cx)));
    assert_eq!(window.read(|app| view.read(app).experts.device), Some(2));
}
