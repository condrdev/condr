//! First-run setup (ADR 0105): when it opens on its own, how it is walked and closed, and
//! what its steps do.

use super::*;
use crate::app::first_run::{FirstRunInTests, Step};
use condr_core::agent_hooks::{HooksAction, HooksReport, HooksState};
use condr_core::protocol::{AgentHooks, AgentRequest, Request};

/// A test App that sees First-run setup as a person would.
fn first_run_cx() -> TestAppContext {
    let cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
        cx.set_global(FirstRunInTests);
    });
    cx
}

fn drawn(window: &mut VisualTestContext, selector: &'static str) -> bool {
    window.update(|window, cx| _ = window.draw(cx));
    window.debug_bounds(selector).is_some()
}

fn click(window: &mut VisualTestContext, selector: &'static str) {
    window.update(|window, cx| _ = window.draw(cx));
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
}

fn step(window: &mut VisualTestContext, view: &Entity<Condr>) -> Option<Step> {
    window.read(|app| {
        view.read(app)
            .first_run
            .as_ref()
            .map(|first_run| first_run.step)
    })
}

fn opened(window: &mut VisualTestContext) -> bool {
    wait_until(window, |window| drawn(window, "first-run"))
}

#[test]
fn first_run_setup_opens_once_on_an_empty_local_device_and_is_walked_and_reopened() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = first_run_cx();
    let (view, window, _server) = connected_condr(&mut cx);
    assert!(
        opened(window),
        "an empty local Device opens First-run setup"
    );
    assert!(
        window.read(|app| view.read(app).remembered.first_run_shown),
        "it is marked shown as it opens"
    );
    assert_eq!(step(window, &view), Some(Step::Appearance));
    // Enter as it opens is Continue, not the first step Kit would focus.
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert_eq!(step(window, &view), Some(Step::Agents));
    click(window, "first-run-step-appearance");
    assert_eq!(step(window, &view), Some(Step::Appearance));

    // The dimmed window behind does not close it.
    window.simulate_click(point(px(4.), px(400.)), Modifiers::default());
    window.run_until_parked();
    assert!(drawn(window, "first-run"));

    // Continue goes on, Back comes back, and the rail goes anywhere.
    assert!(
        !drawn(window, "first-run-back"),
        "the first step has no Back"
    );
    click(window, "first-run-next");
    assert_eq!(step(window, &view), Some(Step::Agents));
    click(window, "first-run-back");
    assert_eq!(step(window, &view), Some(Step::Appearance));
    click(window, "first-run-step-phone");
    assert_eq!(step(window, &view), Some(Step::Phone));
    assert!(
        drawn(window, "companion-ios"),
        "Phone carries the downloads"
    );
    assert!(
        !drawn(window, "pairing-card"),
        "nothing binds Peer-to-peer or Direct, so there is no pairing card"
    );
    assert!(drawn(window, "companion-android"));
    assert!(!drawn(window, "companion-ios-qr"));
    let ios = window.debug_bounds("companion-ios").unwrap();
    window.simulate_mouse_move(ios.center(), None, Modifiers::default());
    window.run_until_parked();
    window
        .executor()
        .advance_clock(std::time::Duration::from_millis(700));
    window.run_until_parked();
    assert!(
        drawn(window, "companion-ios-qr"),
        "hovering a download shows its QR code"
    );
    window.simulate_mouse_move(point(px(4.), px(400.)), None, Modifiers::default());
    window
        .executor()
        .advance_clock(std::time::Duration::from_secs(1));
    window.run_until_parked();

    // Enter on the last step is Done.
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert!(step(window, &view).is_none(), "Done closes it");
    assert!(!drawn(window, "first-run"));

    // The Start Page links it again; it opens at the first step, and Escape closes it.
    assert!(wait_until(window, |window| drawn(
        window,
        "welcome-first-run"
    )));
    click(window, "welcome-first-run");
    assert!(opened(window), "the Start Page reopens it");
    assert_eq!(step(window, &view), Some(Step::Appearance));
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(step(window, &view).is_none(), "Escape closes it");
}

#[test]
fn a_session_with_workspaces_marks_first_run_setup_shown_without_opening_it() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = first_run_cx();
    let (server, endpoint) = start_server();
    let mut admin = ClientConnection::connect_overview(&endpoint, "admin").unwrap();
    admin
        .layout(LayoutCommand::CreateWorkspace {
            root_directory: empty_root(),
            name: None,
        })
        .unwrap()
        .unwrap();
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.read(|app| view.read(app).first_run_decided));
    assert!(window.read(|app| view.read(app).remembered.first_run_shown));
    assert!(step(window, &view).is_none());
    assert!(!drawn(window, "first-run"));

    // Opened by hand, Workspaces lists the Workspace already there.
    window.update(|_, cx| view.update(cx, |this, cx| this.open_first_run(cx)));
    assert!(opened(window));
    click(window, "first-run-step-workspaces");
    assert!(drawn(window, "first-run-workspaces"));
}

#[test]
fn workspaces_are_added_behind_first_run_setup_and_closing_shows_the_last() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = first_run_cx();
    let (view, window, _server) = connected_condr(&mut cx);
    assert!(opened(window));
    click(window, "first-run-step-workspaces");
    assert_eq!(step(window, &view), Some(Step::Workspaces));

    // An empty name is refused under its field, and the dialog stays.
    click(window, "first-run-new-directory");
    assert!(drawn(window, "first-run-form"));
    assert!(
        wait_until(window, |window| window.read(|app| {
            view.read(app)
                .new_workspace
                .as_ref()
                .is_some_and(|form| form.parent.is_some())
        })),
        "the form learns where it would create the directory"
    );
    let parent = TestDirectory::new("first-run-workspaces");
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let form = this.new_workspace.as_mut().unwrap();
            form.parent = Some(parent.0.clone());
            form.taken = Some(Default::default());
            form.name
                .update(cx, |input, cx| input.set_value("", window, cx));
        })
    });
    click(window, "first-run-form-submit");
    assert!(drawn(window, "first-run-form"), "an empty name is refused");

    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let form = this.new_workspace.as_mut().unwrap();
            form.name
                .update(cx, |input, cx| input.set_value("alpha", window, cx));
        })
    });
    click(window, "first-run-form-submit");
    assert!(
        wait_until(window, |window| drawn(window, "first-run-workspaces")),
        "the new Workspace is listed in the step"
    );
    let added = window.read(|app| view.read(app).first_run.as_ref().unwrap().added.clone());
    assert_eq!(added.len(), 1);
    assert!(
        drawn(window, "first-run"),
        "adding one keeps the dialog open"
    );
    assert_eq!(
        window.read(|app| view.read(app).connection(1).unwrap().view_workspace),
        None,
        "the window behind stays on the Start Page"
    );

    click(window, "first-run-later");
    assert!(step(window, &view).is_none());
    assert!(
        wait_until(window, |window| window.read(|app| {
            view.read(app).connection(1).unwrap().view_workspace == Some(added[0])
        })),
        "closing shows the Workspace it added"
    );
}

#[test]
fn agents_lists_what_is_on_path_and_installs_their_hooks() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = first_run_cx();
    let (view, window, _server) = connected_condr(&mut cx);
    assert!(opened(window));
    click(window, "first-run-step-agents");
    // The Server's own answers land before what this test puts in their place.
    assert!(wait_until(window, |window| window.read(|app| {
        let agents = &view.read(app).connection(1).unwrap().agents;
        agents.on_path.is_some() && agents.pending.is_empty()
    })));
    let received = capture_outgoing(window, &view);
    let report = |agent, state| HooksReport {
        agent,
        path: Default::default(),
        state,
        note: None,
        warning: None,
    };
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let agents = &mut this.connection_mut(1).unwrap().agents;
            agents.on_path = Some(vec![AgentKind::Claude, AgentKind::Codex, AgentKind::Goose]);
            agents.hooks = vec![
                report(AgentKind::Claude, HooksState::Missing),
                report(AgentKind::Codex, HooksState::Outdated),
                report(AgentKind::Goose, HooksState::Unsupported),
            ];
            cx.notify();
        })
    });
    assert!(drawn(window, "first-run-agent-claude"));
    assert!(drawn(window, "first-run-hooks-claude"));
    assert!(drawn(window, "first-run-hooks-codex"));
    assert!(drawn(window, "first-run-hooks-goose-state"));
    assert!(drawn(window, "first-run-agents-not-found"));
    assert!(drawn(window, "first-run-test-notification"));

    click(window, "first-run-install-all-hooks");
    let installed: Vec<AgentKind> = received
        .try_iter()
        .filter_map(|message| match message {
            ClientMessage::Call(condr_core::protocol::Call {
                request:
                    Request::Agent(AgentRequest::AgentHooks(AgentHooks {
                        agent,
                        action: HooksAction::Install,
                    })),
                ..
            }) => Some(agent),
            _ => None,
        })
        .collect();
    assert_eq!(installed, vec![AgentKind::Claude, AgentKind::Codex]);

    // With nothing on PATH, every supported Agent links its install page.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1).unwrap().agents.on_path = Some(Vec::new());
            cx.notify();
        })
    });
    assert!(drawn(window, "first-run-install-claude"));
    assert!(!drawn(window, "first-run-install-all-hooks"));
}

#[gpui_kit::test]
fn orchestration_installs_the_condr_skill_for_every_agent_at_once() {
    use condr_core::agent_skill::{SkillAction, SkillState};
    use condr_core::protocol::AgentSkill;
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = first_run_cx();
    let (view, window, _server) = connected_condr(&mut cx);
    assert!(opened(window));
    click(window, "first-run-step-orchestration");
    // The Server's own answer lands before what this test puts in its place.
    assert!(wait_until(window, |window| window.read(|app| {
        let agents = &view.read(app).connection(1).unwrap().agents;
        agents.skill.is_some() && agents.pending.is_empty()
    })));
    let received = capture_outgoing(window, &view);
    show_skill(
        window,
        &view,
        SkillState::Outdated,
        vec![
            (AgentKind::Claude, SkillState::Missing),
            (AgentKind::Codex, SkillState::Installed),
        ],
    );
    assert!(drawn(window, "first-run-agent-claude"));
    assert!(drawn(window, "first-run-skill-claude-state"));
    assert!(drawn(window, "first-run-skill-codex-state"));

    click(window, "first-run-skill");
    let sent: Vec<SkillAction> = received
        .try_iter()
        .filter_map(|message| match message {
            ClientMessage::Call(condr_core::protocol::Call {
                request: Request::Agent(AgentRequest::AgentSkill(AgentSkill { action })),
                ..
            }) => Some(action),
            _ => None,
        })
        .collect();
    assert_eq!(sent, vec![SkillAction::Install]);

    // With no Agent found the button still installs into the shared folder; once
    // installed it only says so.
    show_skill(window, &view, SkillState::Missing, Vec::new());
    assert!(drawn(window, "first-run-skill"));
    assert!(!drawn(window, "first-run-agent-claude"));
    show_skill(window, &view, SkillState::Installed, Vec::new());
    click(window, "first-run-skill");
    assert_eq!(received.try_iter().count(), 0, "Installed does nothing");
}

/// Puts a Skill report in place of the Server's.
fn show_skill(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    state: condr_core::agent_skill::SkillState,
    agents: Vec<(AgentKind, condr_core::agent_skill::SkillState)>,
) {
    use condr_core::agent_skill::{AgentSkillState, SkillReport};
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1).unwrap().agents.skill = Some(SkillReport {
                state,
                agents: agents
                    .into_iter()
                    .map(|(agent, state)| AgentSkillState {
                        agent,
                        path: Default::default(),
                        state,
                    })
                    .collect(),
            });
            cx.notify();
        })
    });
}
