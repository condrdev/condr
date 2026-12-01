//! The Experts page and the Team log viewer (ADR 0082): keeping a Device's Teams, the
//! form's rules, leaving it with changes, an older Server, and a Team run's log.

use super::tasks::{capture, incoming};
use super::*;
use condr_core::{
    Delivery, DeliveryState, MemberStatus, Role, Team, TeamCommand, TeamLogEntry, TeamLogEvent,
    TeamLogUpdate, TeamMessage, TeamResponse, TeamRunId, TeamRunStatus, Viewer,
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

fn click(window: &mut VisualTestContext, selector: &'static str) {
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    draw(window);
}

fn page(window: &mut VisualTestContext, view: &Entity<Condr>) -> ContentPage {
    window.read(|app| view.read(app).main_view().page)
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
    match cli.team(TeamCommand::Get { team: name.into() }).unwrap() {
        Ok(TeamResponse::Team(team)) => Some(team),
        _ => None,
    }
}

fn count_kept(cli: &mut ClientConnection) -> usize {
    match cli.team(TeamCommand::List).unwrap() {
        Ok(TeamResponse::Teams(teams)) => teams.len(),
        other => panic!("{other:?}"),
    }
}

/// ADR 0082: the sidebar's Experts row shows the Device's Teams; a Team opens in the form,
/// a change saves, a new Team breaking a rule says so under its field and is not kept,
/// leaving with changes asks, and Delete asks first.
#[test]
fn the_experts_page_keeps_a_devices_teams() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = experts_gui(&mut cx);
    let Ok(Ok(TeamResponse::Team(_))) = cli.team(TeamCommand::Set { team: pair() }) else {
        panic!("the Server keeps Teams");
    };
    draw(window);

    click(window, "sidebar-experts");
    assert_eq!(page(window, &view), ContentPage::Experts);
    assert!(window.debug_bounds("experts-page").is_some());
    assert!(wait_until(window, |window| {
        draw(window);
        window.debug_bounds("team-pair").is_some()
    }));

    click(window, "team-pair");
    assert!(wait_until(window, |window| {
        draw(window);
        window.debug_bounds("team-form").is_some()
    }));
    click(window, "team-form-name");
    window.simulate_input("!");
    click(window, "team-form-save");
    assert!(wait_until(window, |window| {
        draw(window);
        window.read(|app| {
            view.read(app)
                .experts
                .form
                .as_ref()
                .is_some_and(|form| !form.saving && form.saved.name == "pair!")
        })
    }));
    let renamed = kept(&mut cli, "pair!").expect("the change is kept");
    assert_eq!(renamed.roles, pair().roles, "prompts survive the form");

    // A new Team with a nameless Role says so under it, and nothing is kept.
    click(window, "team-new");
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
    assert_eq!(
        review
            .roles
            .iter()
            .map(|role| (role.name.as_str(), role.agent, role.leader))
            .collect::<Vec<_>>(),
        [
            ("lead", AgentKind::Claude, true),
            ("checker", AgentKind::Codex, false)
        ]
    );

    // Leaving with changes asks: Cancel stays, Discard goes.
    click(window, "team-form-name");
    window.simulate_input(" two");
    assert!(wait_until(window, |window| {
        draw(window);
        window.debug_bounds("team-pair!").is_some()
    }));
    click(window, "team-pair!");
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    click(window, "file-choice-cancel");
    assert!(window.read(|app| {
        view.read(app)
            .experts
            .form
            .as_ref()
            .is_some_and(|form| form.saved.name == "review")
    }));
    click(window, "team-pair!");
    click(window, "file-choice-discard");
    assert!(wait_until(window, |window| {
        draw(window);
        window.read(|app| {
            view.read(app)
                .experts
                .form
                .as_ref()
                .is_some_and(|form| form.saved.name == "pair!")
        })
    }));
    assert!(kept(&mut cli, "review two").is_none());

    click(window, "team-form-delete");
    confirm_alert_dialog(window);
    assert!(wait_until(window, |_| kept(&mut cli, "pair!").is_none()));
    assert_eq!(count_kept(&mut cli), 1);

    click(window, "close-experts");
    assert_eq!(page(window, &view), ContentPage::Workspace);
}

/// ADR 0082: a Server that predates Teams refuses the list, and the page says to update
/// it rather than reporting an error.
#[test]
fn an_older_server_says_to_update_it() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _cli) = experts_gui(&mut cx);
    let sent = capture(window, &view);
    click(window, "sidebar-experts");
    assert!(
        sent.try_iter().any(|message| matches!(
            message,
            ClientMessage::Team {
                command: TeamCommand::List,
                ..
            }
        )),
        "the page asks for the Device's Teams"
    );
    incoming(
        window,
        &view,
        ServerMessage::Error {
            message: condr_core::protocol::UNSUPPORTED_REQUEST.into(),
        },
    );
    assert!(window.read(|app| {
        view.read(app)
            .connection(1)
            .unwrap()
            .device_teams
            .unsupported
    }));
    assert!(window.debug_bounds("team-list").is_none());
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
    assert!(wait_until(window, |window| {
        draw(window);
        window.debug_bounds("team-log-empty").is_some()
    }));
    assert!(window.read(|app| {
        view.read(app)
            .connection(1)
            .unwrap()
            .device_teams
            .watched
            .as_ref()
            .is_some_and(|watched| watched.contains(&workspace))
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
    incoming(
        window,
        &view,
        ServerMessage::TeamLog(TeamLogUpdate {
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
            ],
            reset: true,
        }),
    );
    for drawn in [
        "team-log",
        "team-log-member-lead-1",
        "team-log-member-dev-1",
        "team-log-message-3",
        "team-log-fold-3",
    ] {
        assert!(window.debug_bounds(drawn).is_some(), "{drawn}");
    }
    click(window, "team-log-fold-3");
    assert!(window.read(|app| {
        view.read(app)
            .team_log_unfolded
            .contains(&(1, workspace, 3))
    }));

    incoming(
        window,
        &view,
        ServerMessage::TeamLog(TeamLogUpdate {
            workspace,
            run: Some(status(0)),
            entries: vec![message(DeliveryState::Delivered {
                at: 1_700_000_001_000,
            })],
            reset: false,
        }),
    );
    let log = window.read(|app| {
        let connection = view.read(app).connection(1).unwrap();
        let log = &connection.device_teams.logs[&workspace];
        (log.entries.len(), log.entries[2].clone(), log.run.clone())
    });
    assert_eq!(log.0, 3, "a changed entry replaces its own");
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
        let scroll = &view.read(app).team_log_scroll[&(1, workspace)];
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
    assert!(wait_until(window, |window| {
        draw(window);
        window.debug_bounds("team-log-empty").is_some()
    }));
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
    let update = |entries: Vec<TeamLogEntry>, reset| {
        ServerMessage::TeamLog(TeamLogUpdate {
            workspace,
            run: Some(run.clone()),
            entries,
            reset,
        })
    };
    incoming(window, &view, update((1..=80).map(entry).collect(), true));
    draw(window);
    let (offset, max) = scroll_of(window, &view, workspace);
    assert!(max > 0., "the log overflows its Pane");
    assert!(
        offset >= max - 4.,
        "it opens at the bottom: {offset} of {max}"
    );

    incoming(window, &view, update(vec![entry(81)], false));
    draw(window);
    let (offset, max) = scroll_of(window, &view, workspace);
    assert!(
        offset >= max - 4.,
        "it follows a new message: {offset} of {max}"
    );

    window.read(|app| {
        view.read(app).team_log_scroll[&(1, workspace)].set_offset(gpui_kit::point(px(0.), px(0.)))
    });
    incoming(window, &view, update(vec![entry(82)], false));
    draw(window);
    assert_eq!(
        scroll_of(window, &view, workspace).0,
        0.,
        "scrolled up, it stays put"
    );
}
