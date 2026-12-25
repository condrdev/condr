//! Starting a Chat (ADR 0115): what each way of it sends, and for which place.

use super::tasks::{answered, capture};
use super::*;
use crate::app::new_chat::OpensAs;
use condr_core::chat::Origin;
use condr_core::protocol::{
    Answer, Call, Caller, ChatOpen, ChatOpened, ChatPlace, ChatRequest, Failure, LayoutApplied,
    LayoutRequest, LayoutResult, Request,
};
use condr_core::{ChatContent, PaneContent};
use std::sync::mpsc::Receiver;

pub(super) const NEW_CHAT: &str = if cfg!(target_os = "macos") {
    "cmd-shift-t"
} else {
    "alt-shift-t"
};
const NEW_TAB: &str = if cfg!(target_os = "macos") {
    "cmd-t"
} else {
    "ctrl-shift-t"
};

pub(super) fn draw(window: &mut VisualTestContext) {
    window.update(|window, cx| _ = window.draw(cx));
}

pub(super) fn click(window: &mut VisualTestContext, selector: &'static str) {
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    draw(window);
}

pub(super) fn press(window: &mut VisualTestContext, keys: &str) {
    window.simulate_keystrokes(keys);
    window.run_until_parked();
    draw(window);
}

/// A GUI on a Device with one Workspace, Claude Code and Codex, and what it sends from
/// then on, which never reaches the Server.
pub(super) fn chat_gui(
    cx: &mut TestAppContext,
) -> (
    Entity<Condr>,
    &mut VisualTestContext,
    TestServer,
    Receiver<ClientMessage>,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, server) = connected_condr(cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    assert!(
        wait_until(window, |window| window.read(|app| {
            let view = view.read(app);
            let connection = view.connection(1).unwrap();
            view.presented().is_some()
                && connection.new_chats.supported
                && connection.agents.on_path.is_some()
        })),
        "a Server that names OpenChat is asked which Agents it has"
    );
    let sent = capture(window, &view);
    installed(window, &view, &[AgentKind::Claude, AgentKind::Codex]);
    settle_sidebars(window, &view);
    (view, window, server, sent)
}

fn installed(window: &mut VisualTestContext, view: &Entity<Condr>, agents: &[AgentKind]) {
    let agents = agents.to_vec();
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1).unwrap().agents.on_path = Some(agents);
            cx.notify();
        })
    });
    draw(window);
}

pub(super) fn presented(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
) -> (WorkspaceId, PaneId) {
    window.read(|app| {
        let (_, session, workspace, tab) = view.read(app).presented().unwrap();
        let pane = session.tab(tab).unwrap().focused_pane().unwrap();
        (workspace, pane.id())
    })
}

/// What opens something among what was sent.
#[derive(Debug, PartialEq)]
enum Opens {
    Terminal,
    Chat(ChatPlace, AgentKind),
}

fn opens(sent: &Receiver<ClientMessage>) -> Vec<Opens> {
    calls(sent)
        .into_iter()
        .filter_map(|call| match call.request {
            Request::Layout(LayoutRequest::ApplyLayout(LayoutCommand::CreateTab { .. })) => {
                Some(Opens::Terminal)
            }
            Request::Chat(ChatRequest::OpenChat(open)) => {
                assert_eq!(open.by, Caller::app(Origin::Desktop));
                assert_eq!(open.conversation, None);
                Some(Opens::Chat(open.place, open.agent))
            }
            _ => None,
        })
        .collect()
}

pub(super) fn calls(sent: &Receiver<ClientMessage>) -> Vec<Call> {
    sent.try_iter()
        .filter_map(|message| match message {
            ClientMessage::Call(call) => Some(call),
            _ => None,
        })
        .collect()
}

pub(super) fn new_tabs_open(window: &mut VisualTestContext, view: &Entity<Condr>, opens: OpensAs) {
    window.update(|_, cx| view.update(cx, |this, cx| this.set_new_tab_opens(opens, cx)));
    draw(window);
}

#[test]
fn plus_opens_what_the_setting_says_and_its_menu_opens_either() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (workspace, _) = presented(window, &view);
    let chat = |agent| Opens::Chat(ChatPlace::NewTab(workspace), agent);

    click(window, "new-tab");
    assert_eq!(opens(&sent), [Opens::Terminal], "a terminal by default");
    press(window, NEW_CHAT);
    assert_eq!(opens(&sent), [chat(AgentKind::Claude)]);
    click(window, "new-tab-menu");
    press(window, "down down enter");
    assert_eq!(opens(&sent), [chat(AgentKind::Claude)]);

    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.remember(cx, |state| state.chat_agent = Some(AgentKind::Codex))
        })
    });
    new_tabs_open(window, &view, OpensAs::Chat);
    click(window, "new-tab");
    assert_eq!(
        opens(&sent),
        [chat(AgentKind::Codex)],
        "the setting, with the Agent used last"
    );
    press(window, NEW_TAB);
    assert_eq!(opens(&sent), [chat(AgentKind::Codex)]);
    click(window, "new-tab-menu");
    press(window, "down enter");
    assert_eq!(opens(&sent), [Opens::Terminal], "the menu still has both");
}

#[test]
fn a_device_that_can_have_no_chat_greys_what_opens_one() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    new_tabs_open(window, &view, OpensAs::Chat);
    let assert_only_terminals = |window: &mut VisualTestContext| {
        draw(window);
        let reason = window.read(|app| view.read(app).no_chat_reason(1));
        assert!(reason.is_some());
        click(window, "new-tab");
        assert_eq!(opens(&sent), [Opens::Terminal], "`+` falls back");
        press(window, NEW_CHAT);
        assert_eq!(opens(&sent), []);
        // Down goes over what is greyed, and around to Terminal.
        click(window, "new-tab-menu");
        press(window, "down down enter");
        assert_eq!(opens(&sent), [Opens::Terminal]);
        reason
    };
    installed(window, &view, &[AgentKind::OpenCode]);
    let no_agent = assert_only_terminals(window);

    installed(window, &view, &[AgentKind::Claude]);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1).unwrap().new_chats.supported = false;
        })
    });
    let old_server = assert_only_terminals(window);
    assert_ne!(no_agent, old_server);
}

#[test]
fn a_pane_menu_opens_a_chat_beside_it_and_an_opened_chat_is_shown() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (workspace, pane) = presented(window, &view);
    click(
        window,
        leaked_selector(format!("terminal-pane-menu-{}", pane.as_u64())),
    );
    // Find, Split Right and Split Down come first.
    press(window, "down down down down enter");
    let place = ChatPlace::Beside {
        pane,
        direction: SplitDirection::Horizontal,
    };
    assert_eq!(opens(&sent), [Opens::Chat(place, AgentKind::Claude)]);

    // The Server's answer comes after the Tab it made: here, one the Client has already.
    let request = ChatOpen {
        place,
        agent: AgentKind::Claude,
        directory: None,
        conversation: None,
        here: false,
        trust_folder: false,
        name: None,
        by: Caller::app(Origin::Desktop),
    };
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let mut session = this.connection(1).unwrap().session().unwrap().clone();
            session.create_tab(workspace, None).unwrap();
            this.connection_mut(1)
                .unwrap()
                .put_event(SessionEvent::LayoutChanged {
                    snapshot: session.snapshot(),
                    zoomed_panes: Vec::new(),
                })
                .unwrap();
            this.select_pane(1, pane, window, cx);
        });
    });
    let (tab, opened) = window.read(|app| {
        let session = view.read(app).active_session().unwrap();
        let tab = session.workspace(workspace).unwrap().tabs().last().unwrap();
        (tab.id(), tab.focused_pane().unwrap().id())
    });
    assert_ne!(presented(window, &view).1, opened);
    let answer = |window: &mut VisualTestContext, outcome| {
        answered(
            window,
            &view,
            Answer::OpenChat {
                id: 900,
                request: request.clone(),
                outcome,
            },
        );
    };
    answer(
        window,
        Ok(ChatOpened {
            workspace,
            tab,
            pane: opened,
            already_open: false,
        }),
    );
    assert_eq!(presented(window, &view).1, opened);
    assert!(window.read(|app| view.read(app).last_error.is_none()));
    answer(window, Err(Failure::new("io", "claude is gone")));
    assert!(window.read(|app| view.read(app).last_error.is_some()));
}

#[test]
fn a_tab_that_shows_a_chat_has_its_icon() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    let tab = window.read(|app| view.read(app).presented().unwrap().3);
    let icon = leaked_selector(format!("tab-chat-{}", tab.as_u64()));
    assert!(window.debug_bounds(icon).is_none());
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection_mut(1).unwrap();
            let mut session = connection.session().unwrap().clone();
            assert!(session.set_pane_content(
                pane,
                PaneContent::Chat(ChatContent {
                    agent: AgentKind::Claude,
                    directory: empty_root(),
                    session_id: None,
                    title: None,
                    mode: None,
                    model: None,
                    effort: None,
                }),
            ));
            connection
                .put_event(SessionEvent::LayoutChanged {
                    snapshot: session.snapshot(),
                    zoomed_panes: Vec::new(),
                })
                .unwrap();
            cx.notify();
        })
    });
    draw(window);
    assert!(window.debug_bounds(icon).is_some());
}

#[test]
fn search_opens_a_chat_and_the_past_conversations() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (workspace, _) = presented(window, &view);
    let search = |window: &mut VisualTestContext, words: &str| {
        press(window, &format!("{SECONDARY}-shift-p"));
        window.simulate_input(words);
        window.run_until_parked();
        press(window, "enter");
    };
    search(window, "new chat");
    let place = ChatPlace::NewTab(workspace);
    assert_eq!(opens(&sent), [Opens::Chat(place, AgentKind::Claude)]);
    search(window, "past conversations");
    assert!(window.debug_bounds("past-conversations").is_some());
    press(window, "escape");

    installed(window, &view, &[]);
    search(window, "new chat");
    assert_eq!(opens(&sent), []);
    assert!(
        window.update(|window, cx| window.has_active_dialog(cx)),
        "what is greyed does nothing, and Search stays"
    );
}

#[test]
fn a_new_workspace_opens_on_what_the_setting_says_and_a_clone_on_a_terminal() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (workspace_id, pane_id) = presented(window, &view);
    let tab_id = window.read(|app| view.read(app).presented().unwrap().3);
    let make = |window: &mut VisualTestContext, clone_url: Option<&str>| {
        let command = LayoutCommand::CreateWorkspaceDirectory {
            parent_directory: empty_root(),
            directory_name: "api".into(),
            name: None,
            clone_url: clone_url.map(Into::into),
        };
        window.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.send_new_workspace_layout(1, command.clone(), window, cx)
            })
        });
        let id = calls(&sent)
            .into_iter()
            .find_map(|call| matches!(call.request, Request::Layout(_)).then_some(call.id))
            .expect("the Workspace is asked for");
        answered(
            window,
            &view,
            Answer::ApplyLayout {
                id,
                request: command,
                outcome: Ok(LayoutApplied {
                    sequence: 0,
                    result: LayoutResult::WorkspaceCreated {
                        workspace_id,
                        tab_id,
                        pane_id,
                    },
                }),
            },
        );
        opens(&sent)
    };
    assert_eq!(make(window, None), []);
    new_tabs_open(window, &view, OpensAs::Chat);
    assert_eq!(
        make(window, None),
        [Opens::Chat(
            ChatPlace::InsteadOf(pane_id),
            AgentKind::Claude
        )]
    );
    assert_eq!(make(window, Some("https://example.com/api.git")), []);
}

#[test]
fn a_new_worktree_opens_as_a_terminal_until_a_chat_is_chosen() {
    let _serial_guard = acquire_visual_test_lock();
    let repository = TestDirectory::new("new-worktree-chat");
    run_git(&repository.0, ["init", "--initial-branch", "main"]);
    run_git(&repository.0, ["config", "user.name", "Condr Tests"]);
    run_git(
        &repository.0,
        ["config", "user.email", "condr@example.invalid"],
    );
    run_git(&repository.0, ["commit", "--allow-empty", "-m", "initial"]);
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: repository.0.clone(),
            });
        });
    });
    assert!(wait_until(window, |window| window.read(|app| {
        let view = view.read(app);
        let connection = view.connection(1).unwrap();
        view.presented().is_some()
            && !connection.model.workspace_git().is_empty()
            && connection.agents.on_path.is_some()
    })));
    installed(window, &view, &[AgentKind::Codex]);
    new_tabs_open(window, &view, OpensAs::Chat);
    let parent = presented(window, &view).0;
    let create = |window: &mut VisualTestContext, branch: &str, chat: bool| {
        window.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.prompt_create_worktree_on(1, parent, None, window, cx)
            });
        });
        window.run_until_parked();
        draw(window);
        window.simulate_input(branch);
        // Every row the Server's answers add or take away has to be there before a click.
        assert!(wait_until(window, |window| window.read(|app| {
            let view = view.read(app);
            let form = view.new_worktree.as_ref().unwrap();
            view.check_new_worktree(&form.borrow(), app).is_ok()
                && view
                    .branch_source_for(1, parent)
                    .is_some_and(|source| source.fetching.is_none())
        })));
        draw(window);
        if chat {
            click(window, "new-worktree-opens-chat");
        }
        let sent = chat.then(|| capture(window, &view));
        click(window, "dialog-primary-action");
        sent
    };
    // The first is made for real, in a terminal whatever a new Tab opens as.
    create(window, "in-a-terminal", false);
    assert!(wait_until(window, |window| window.read(|app| {
        let session = view.read(app).active_session().unwrap();
        session.workspaces().iter().any(|workspace| {
            workspace.root_directory().ends_with("in-a-terminal")
                && workspace.tabs()[0].panes()[0].is_terminal()
        })
    })));
    let sent = create(window, "in-a-chat", true).unwrap();
    let chats = calls(&sent)
        .into_iter()
        .filter_map(|call| match call.request {
            Request::Layout(LayoutRequest::ApplyLayout(LayoutCommand::CreateWorktree {
                chat,
                ..
            })) => Some(chat),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(chats, [Some(AgentKind::Codex)]);
}
