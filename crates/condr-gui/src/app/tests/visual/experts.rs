//! The Experts page (ADR 0082, ADR 0120): a Device's Teams as cards, a Team read-only and in
//! its form with what its Roles start with, the template, Start, and an older Server.

use super::tasks::{answered, capture};
use super::*;
use crate::app::experts::Shown;
use condr_core::chat::{ChatAbilities, ChatChoice, ChatModel, ChatOffer, FAST_SPEED};
use condr_core::protocol::{
    Answer, Call, ChatRequest, Failure, GroupRequest, GroupStarted, Request, TeamRequest,
    TeamResponse, kind,
};
use condr_core::{Role, RoleSettings, Team};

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
    // A form would have the Server ask the CLIs of this machine what they offer.
    with_groups(window, &view, false);
    (view, window, server, cli)
}

/// Whether the Server has group chats.
fn with_groups(window: &mut VisualTestContext, view: &Entity<Condr>, supported: bool) {
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1).unwrap().groups.supported = supported;
            cx.notify();
        })
    });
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
        settings: RoleSettings::default(),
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

    // A card shows its Team read-only: the Leader, then the other Roles.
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
        crate::app::experts::form::first_agent(condr.connection(key))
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

/// Start asks the Server for a group chat of the Team in the Workspace the window shows; a
/// refusal stays under the Workspace, and once it is there its Pane shows.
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
    assert!(!has_dialog(window), "the Server has no group chats");
    with_groups(window, &view, true);
    draw(window);
    click(window, "team-start-pair");
    assert!(has_dialog(window));
    assert_eq!(
        shown(window, &view),
        None,
        "a card's Start leaves the cards shown"
    );
    assert!(window.debug_bounds("team-start").is_some());
    let sent = capture(window, &view);
    // The dialog comes in from above.
    let mut before = None;
    assert!(wait_until(window, |window| {
        draw(window);
        let bounds = window.debug_bounds("dialog-primary-action");
        std::mem::replace(&mut before, bounds) == bounds
    }));
    press_key(window, "enter");
    let start = |message: ClientMessage| match message {
        ClientMessage::Call(Call {
            id,
            request: Request::Group(GroupRequest::StartGroup(start)),
            ..
        }) => Some((id, start)),
        _ => None,
    };
    let (id, request) = sent
        .try_iter()
        .find_map(start)
        .expect("Start asks the Server");
    assert_eq!(request.team, "pair");
    assert_eq!(
        request.workspace,
        Some(workspace),
        "the Workspace the window shows"
    );
    assert_eq!(request.message, None, "what it is for is said in the group");
    assert!(has_dialog(window), "the answer closes it");

    answered(
        window,
        &view,
        Answer::StartGroup {
            id,
            request: request.clone(),
            outcome: Err(Failure::new(kind::UNAVAILABLE, "Codex is not installed")),
        },
    );
    assert!(has_dialog(window));
    assert!(window.debug_bounds("field-error").is_some());

    // The answer goes with the connection, and Start can be pressed again.
    click(window, "dialog-primary-action");
    assert!(sent.try_iter().find_map(start).is_some());
    window.update(|_, cx| view.update(cx, |this, _| this.start_lost(1)));
    draw(window);
    assert!(window.debug_bounds("field-error").is_some());

    click(window, "dialog-primary-action");
    let (id, request) = sent.try_iter().find_map(start).expect("Start asks again");
    answered(
        window,
        &view,
        Answer::StartGroup {
            id,
            request,
            outcome: Ok(GroupStarted {
                workspace,
                tab,
                group: pane,
            }),
        },
    );
    assert!(wait_until(window, |window| {
        !has_dialog(window) && page(window, &view) == ContentPage::Workspace
    }));
}

/// What an Agent's CLI offers, made up.
fn offer() -> ChatOffer {
    let choice = |id: &str| ChatChoice {
        id: id.into(),
        label: id.to_uppercase(),
        description: None,
    };
    ChatOffer {
        abilities: ChatAbilities {
            ultracode: true,
            ..ChatAbilities::default()
        },
        modes: vec![choice("ask"), choice("auto")],
        models: vec![
            ChatModel {
                id: "big".into(),
                label: "Big".into(),
                description: None,
                efforts: vec![choice("low"), choice("medium"), choice("high")],
                speeds: vec![choice(FAST_SPEED)],
                takes_images: true,
            },
            ChatModel {
                id: "small".into(),
                label: "Small".into(),
                description: None,
                efforts: Vec::new(),
                speeds: Vec::new(),
                takes_images: false,
            },
        ],
        commands: Vec::new(),
    }
}

/// ADR 0120: a Role's model, effort, Fast mode, Ultracode and permission mode are chosen from
/// what its Agent's CLI offers on the Device, the CLI's own until then, and another Agent
/// takes none of them over.
#[test]
fn a_role_is_given_the_model_and_the_mode_its_members_start_with() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = experts_gui(&mut cx);
    let Ok(Ok(TeamResponse::SetTeam(_))) = cli.team(TeamRequest::SetTeam(pair())) else {
        panic!("the Server keeps Teams");
    };
    draw(window);
    click(window, "sidebar-experts");
    click_when_drawn(window, "team-pair");
    assert!(wait_until(window, |window| {
        window.read(|app| view.read(app).experts.team.is_some())
    }));
    draw(window);
    let sent = capture(window, &view);
    with_groups(window, &view, true);
    draw(window);
    click(window, "experts-edit");
    let asked: Vec<_> = sent
        .try_iter()
        .filter_map(|message| match message {
            ClientMessage::Call(Call {
                id,
                request: Request::Chat(ChatRequest::GetChatOffer(query)),
                ..
            }) => Some((id, query)),
            _ => None,
        })
        .collect();
    assert_eq!(asked.len(), 2, "one for each Agent of the Team");
    for (id, query) in asked {
        let outcome = match query.agent {
            AgentKind::Claude => Ok(offer()),
            _ => Err(Failure::new(kind::UNAVAILABLE, "not signed in")),
        };
        answered(
            window,
            &view,
            Answer::GetChatOffer {
                id,
                request: query,
                outcome,
            },
        );
    }
    let settings = |window: &mut VisualTestContext, role: usize| {
        window.read(|app| {
            let form = view.read(app).experts.form.as_ref().unwrap();
            form.roles[role].settings.clone()
        })
    };
    let choose = |window: &mut VisualTestContext, button: &'static str, downs: usize| {
        click(window, button);
        for _ in 0..downs {
            press_key(window, "down");
        }
        press_key(window, "enter");
        draw(window);
    };
    draw(window);
    // The CLI's own comes first, and is where the menu starts.
    choose(window, "team-role-model-0", 1);
    choose(window, "team-role-mode-0", 2);
    assert_eq!(
        settings(window, 0),
        RoleSettings {
            mode: Some("auto".into()),
            model: Some("big".into()),
            ..RoleSettings::default()
        }
    );

    // With a model the menu has its effort, as a slider, and its switches.
    click(window, "team-role-model-0");
    press_key(window, "left");
    assert_eq!(settings(window, 0).effort.as_deref(), Some("low"));
    let slider = window.debug_bounds("chat-effort").expect("a slider");
    window.simulate_click(
        point(slider.right() - px(2.), slider.center().y),
        Modifiers::default(),
    );
    draw(window);
    assert_eq!(settings(window, 0).effort.as_deref(), Some("high"));
    click(window, "chat-fast");
    click(window, "team-role-model-0");
    click(window, "chat-ultracode");
    let set = settings(window, 0);
    assert_eq!(set.speed.as_deref(), Some(FAST_SPEED));
    assert_eq!(set.ultracode, Some(true));
    click(window, "team-form-save");
    assert!(wait_until(window, |window| {
        draw(window);
        sent.try_iter().any(|message| {
            matches!(
                message,
                ClientMessage::Call(Call {
                    request: Request::Team(TeamRequest::SetTeam(team)),
                    ..
                }) if team.roles[0].settings == set
            )
        })
    }));

    // Another Agent has models of its own.
    window.update(|_, cx| view.update(cx, |this, cx| this.set_role_agent(0, AgentKind::Codex, cx)));
    assert_eq!(settings(window, 0), RoleSettings::default());
}

/// ADR 0120: a Team with a Role whose Agent has no Chat says so, and can neither start nor be
/// saved.
#[test]
fn a_team_with_an_agent_that_has_no_chat_cannot_start() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _cli) = experts_gui(&mut cx);
    click(window, "sidebar-experts");
    with_groups(window, &view, true);
    let mut team = pair();
    team.roles[1].agent = AgentKind::Copilot;
    let kept = team.clone();
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection(1).unwrap();
            assert!(crate::app::experts::no_start(&kept, connection).is_some());
            assert!(crate::app::experts::no_start(&pair(), connection).is_none());
            this.experts.form = Some(crate::app::experts::TeamForm::new(1, &kept, window, cx));
            cx.notify();
        })
    });
    draw(window);
    assert!(window.debug_bounds("field-error").is_some());
    assert!(window.debug_bounds("team-role-model-0").is_some());
    assert!(window.debug_bounds("team-role-model-1").is_none());
    let sent = capture(window, &view);
    click(window, "team-form-name");
    window.simulate_input("!");
    click(window, "team-form-save");
    assert!(sent.try_iter().all(|message| !matches!(
        message,
        ClientMessage::Call(Call {
            request: Request::Team(TeamRequest::SetTeam(_)),
            ..
        })
    )));
}

/// A Role's Agent is chosen as an empty Chat's is: from those the Device has, one that takes
/// no Task too, with the others a step further in, where none can be chosen.
#[test]
fn a_roles_agent_is_one_the_device_has() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _cli) = experts_gui(&mut cx);
    click(window, "sidebar-experts");
    // The Server's own answer would take the place of this one.
    assert!(wait_until(window, |window| window.read(|app| {
        let agents = &view.read(app).connection(1).unwrap().agents;
        agents.on_path.is_some() && agents.pending.is_empty()
    })));
    let _sent = capture(window, &view);
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let installed = vec![AgentKind::Claude, AgentKind::Codex, AgentKind::Kimi];
            this.connection_mut(1).unwrap().agents.on_path = Some(installed);
            this.experts.form = Some(crate::app::experts::TeamForm::new(1, &pair(), window, cx));
            cx.notify();
        })
    });
    let agent = |window: &mut VisualTestContext| {
        window.read(|app| view.read(app).experts.form.as_ref().unwrap().roles[0].agent)
    };
    let before = agent(window);
    // The last row opens the others.
    click(window, "team-role-agent-0");
    window.simulate_keystrokes("up right down enter");
    assert_eq!(agent(window), before);
    window.simulate_keystrokes("escape escape");
    click(window, "team-role-agent-0");
    window.simulate_keystrokes("up up enter");
    assert_eq!(agent(window), AgentKind::Kimi);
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
