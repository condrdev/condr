//! Starting Chats on a Server that opens them (ADR 0115, "Tests"): `claude` and `codex` are
//! `fake-agent`, the stand-in that says what they were recorded saying.

use super::handover::{focused, shows};
use super::new_chat::{NEW_CHAT, click, draw, new_tabs_open, presented, press};
use super::tasks::{create_task, open_form};
use super::*;
use crate::app::new_chat::OpensAs;
use condr_core::chat::{MessageId, MessagePart, Origin};
use condr_core::protocol::{
    Answer, Caller, ChatOpen, ChatPlace, ChatRequest, ChatSend, ChatWait, ChatWaited, LayoutResult,
};
use std::path::{Path, PathBuf};
use std::process::Command;

const ROOT: &str = "CONDR_TEST_STAND_IN";

/// Runs `test`, `module`'s `name`, in a process of its own: only its environment names the
/// stand-in and homes of the test's own, so nothing here reads the user's agents and no other
/// test sees a changed `PATH`.
pub(super) fn with_stand_in(module: &str, name: &str, test: impl FnOnce(&Path)) {
    if let Some(root) = std::env::var_os(ROOT) {
        return test(Path::new(&root));
    }
    let own = std::env::current_exe().unwrap();
    // `cargo test --workspace` builds them; for `-p condr-gui` alone they are as they last
    // were.
    let built = |name: &str| {
        let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        (own.ancestors().map(|directory| directory.join(&file)))
            .find(|path| path.is_file())
            .expect("`cargo build -p condr-server --features fake-agent` builds it")
    };
    let fake = built("fake-agent");
    let root = TestDirectory::new("stand-in");
    for directory in ["bin", "work", "home", "claude", "codex"] {
        std::fs::create_dir_all(root.0.join(directory)).unwrap();
    }
    for cli in ["claude", "codex"] {
        let cli = format!("{cli}{}", std::env::consts::EXE_SUFFIX);
        std::fs::copy(&fake, root.0.join("bin").join(cli)).unwrap();
    }
    // What the stand-in's hooks run in a terminal. On Windows this process has the name there.
    let condr = built("condr");
    let hooks =
        (root.0.join(if cfg!(windows) { "" } else { "bin" })).join(condr.file_name().unwrap());
    std::fs::copy(&condr, &hooks).unwrap();
    let bin = [root.0.join("bin")];
    let path = if cfg!(windows) {
        let own = std::env::var_os("PATH").unwrap();
        std::env::join_paths(bin.into_iter().chain(std::env::split_paths(&own)))
    } else {
        std::env::join_paths(bin.into_iter().chain(["/usr/bin".into(), "/bin".into()]))
    };
    // The Server is in this process: a hook that looks for it above its Agent stops here, not
    // at the Agent, or the Server, a developer may run the tests from. On Windows a process has
    // the name of its file, and a Pane's PATH is the registry's after that file's folder: only
    // there does its shell find the stand-ins.
    #[cfg(windows)]
    let own = {
        let here = root.0.join("bin/condr.exe");
        std::fs::hard_link(&own, &here)
            .or_else(|_| std::fs::copy(&own, &here).map(|_| ()))
            .unwrap();
        here
    };
    let mut command = Command::new(&own);
    let module = module.split_once("::").unwrap().1;
    #[cfg(unix)]
    std::os::unix::process::CommandExt::arg0(&mut command, "condr");
    command
        .args([
            "server",
            "--exact",
            &format!("{module}::{name}"),
            "--nocapture",
        ])
        .env(ROOT, &root.0)
        .env("PATH", path.unwrap())
        .env("CLAUDE_CONFIG_DIR", root.0.join("claude"))
        .env("CODEX_HOME", root.0.join("codex"))
        .env("CONDR_FAKE_AGENT_LOG", root.0.join("log"))
        .env("CONDR_FAKE_AGENT_CONDR", hooks);
    // A shell of the user's could put another `claude` first.
    #[cfg(unix)]
    command
        .env("SHELL", "/bin/sh")
        .env("HOME", root.0.join("home"));
    let output = command.output().unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && said.contains("1 passed"),
        "{said}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A GUI on `server`, which has said that Claude Code and Codex are installed.
pub(super) fn gui(
    cx: &mut TestAppContext,
    server: TestServer,
    endpoint: Endpoint,
) -> (Entity<Condr>, &mut VisualTestContext, TestServer) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, server) = connected_condr_with(cx, server, endpoint);
    let installed = [AgentKind::Claude, AgentKind::Codex];
    assert!(wait_until(window, |window| window.read(|app| {
        let agents = &view.read(app).connection(1).unwrap().agents;
        // On Windows the developer's own others are found as well.
        (agents.on_path.as_deref())
            .is_some_and(|found| installed.iter().all(|agent| found.contains(agent)))
    })));
    (view, window, server)
}

pub(super) fn new_workspace(window: &mut VisualTestContext, view: &Entity<Condr>, root: &Path) {
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.new_workspace_on(1, root.to_path_buf(), window, cx)
        })
    });
}

/// The Panes of the Tab shown, once it `shows` that; the focused one is `presented`.
#[track_caller]
pub(super) fn wait_for_panes(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    shows: impl Fn(&[condr_core::Pane]) -> bool,
) {
    let mut panes = Vec::new();
    let found = wait_until(window, |window| {
        window.read(|app| {
            let presented = view.read(app).presented();
            panes = presented.map_or(Vec::new(), |(_, session, _, tab)| {
                session.tab(tab).unwrap().panes().to_vec()
            });
            shows(&panes)
        })
    });
    let error = window.read(|app| view.read(app).last_error.clone());
    assert!(found, "{panes:?} {error:?}");
    draw(window);
}

fn is_chat_in(pane: &condr_core::Pane, agent: AgentKind, directory: &Path) -> bool {
    pane.chat()
        .is_some_and(|chat| chat.agent == agent && chat.directory == directory)
}

pub(super) fn tabs(window: &mut VisualTestContext, view: &Entity<Condr>) -> usize {
    window.read(|app| {
        let (_, session, workspace, _) = view.read(app).presented().unwrap();
        session.workspace(workspace).unwrap().tabs().len()
    })
}

#[test]
fn a_chat_opens_in_a_tab_beside_a_pane_and_as_a_new_workspaces_first() {
    let name = "a_chat_opens_in_a_tab_beside_a_pane_and_as_a_new_workspaces_first";
    with_stand_in(module_path!(), name, |root| {
        let _serial_guard = acquire_visual_test_lock();
        let mut cx = TestAppContext::single();
        let (server, endpoint) = start_server();
        let (view, window, _server) = gui(&mut cx, server, endpoint);
        let work = root.join("work");
        new_workspace(window, &view, &work);
        wait_for_panes(
            window,
            &view,
            |panes| matches!(panes, [pane] if pane.is_terminal()),
        );
        settle_sidebars(window, &view);
        let (_, terminal) = presented(window, &view);

        click(
            window,
            leaked_selector(format!("terminal-pane-menu-{}", terminal.as_u64())),
        );
        press(window, "down down down down down enter");
        wait_for_panes(window, &view, |panes| {
            matches!(panes, [shell, chat]
                if shell.id() == terminal && is_chat_in(chat, AgentKind::Claude, &work))
        });
        assert_ne!(presented(window, &view).1, terminal, "it has the focus");
        assert_eq!(tabs(window, &view), 1);

        press(window, NEW_CHAT);
        wait_for_panes(
            window,
            &view,
            |panes| matches!(panes, [chat] if is_chat_in(chat, AgentKind::Claude, &work)),
        );
        assert_eq!(tabs(window, &view), 2);

        // The shell of a Workspace just made is hardly up when its Pane is to be a Chat.
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                this.remember(cx, |state| state.chat_agent = Some(AgentKind::Codex))
            })
        });
        new_tabs_open(window, &view, OpensAs::Chat);
        let elsewhere = root.join("home");
        new_workspace(window, &view, &elsewhere);
        wait_for_panes(
            window,
            &view,
            |panes| matches!(panes, [chat] if is_chat_in(chat, AgentKind::Codex, &elsewhere)),
        );
        assert_eq!(tabs(window, &view), 1);
        assert!(window.read(|app| view.read(app).last_error.is_none()));
    });
}

/// ADR 0115, "Starting one": the Pane, its folder and the keyboard stay, whichever is there.
#[test]
fn a_new_terminal_and_an_empty_chat_take_each_others_place() {
    let name = "a_new_terminal_and_an_empty_chat_take_each_others_place";
    with_stand_in(module_path!(), name, |root| {
        let _serial_guard = acquire_visual_test_lock();
        let mut cx = TestAppContext::single();
        let (server, endpoint) = start_server();
        let (view, window, _server) = gui(&mut cx, server, endpoint);
        let work = root.join("work");
        new_workspace(window, &view, &work);
        wait_for_panes(
            window,
            &view,
            |panes| matches!(panes, [pane] if pane.is_terminal()),
        );
        settle_sidebars(window, &view);
        let (_, pane) = presented(window, &view);
        let button = leaked_selector(format!("pane-switch-{}", pane.as_u64()));
        for to_chat in [true, false, true] {
            assert!(wait_until(window, |window| {
                let offer = window.read(|app| view.read(app).switch_offer(1, pane));
                offer.is_some_and(|offer| !offer.under_way)
            }));
            draw(window);
            click(window, button);
            wait_for_panes(window, &view, |panes| {
                let [shown] = panes else { return false };
                let same = shown.id() == pane && shown.cwd() == Some(&work);
                same && shown.is_terminal() != to_chat
            });
            if to_chat {
                assert!(wait_until(window, |window| shows(window, "chat-trust-yes")));
            } else {
                assert!(focused(window, &view, pane));
            }
        }
        click(window, "chat-trust-yes");
        assert!(wait_until(window, |window| focused(window, &view, pane)));
        assert!(window.read(|app| view.read(app).last_error.is_none()));
    });
}

/// Has a conversation with Claude Code in `folder` of a new Workspace of `root`, and closes
/// it.
fn converse(client: &mut ClientConnection, root: &Path, folder: PathBuf, says: &str) {
    let by = Caller::app(Origin::Desktop);
    let create = LayoutCommand::CreateWorkspace {
        root_directory: root.to_path_buf(),
        name: None,
    };
    let created = client.layout(create).unwrap().unwrap();
    let LayoutResult::WorkspaceCreated { workspace_id, .. } = created else {
        panic!("{created:?}");
    };
    let open = ChatOpen {
        place: ChatPlace::NewTab(workspace_id),
        agent: AgentKind::Claude,
        directory: Some(folder),
        conversation: None,
        here: false,
        trust_folder: true,
        name: None,
        by,
    };
    let Answer::OpenChat { outcome, .. } = client.call(ChatRequest::OpenChat(open)).unwrap() else {
        panic!("OpenChat's answer");
    };
    let pane = outcome.unwrap().pane;
    let id = MessageId::from_u128(workspace_id.as_u64().into());
    let message = ChatSend::new(pane, id, vec![MessagePart::Text(says.into())], by);
    client.call(ChatRequest::SendChatMessage(message)).unwrap();
    let wait = ChatWait {
        pane,
        id,
        timeout_ms: TEST_TIMEOUT.as_millis() as u64,
        caller: None,
    };
    let waited = client.call(ChatRequest::WaitForChatMessage(wait)).unwrap();
    assert!(
        matches!(
            &waited,
            Answer::WaitForChatMessage {
                outcome: Ok(ChatWaited::Ended { .. }),
                ..
            }
        ),
        "{waited:?}"
    );
    let close = LayoutCommand::CloseWorkspace { workspace_id };
    client.layout(close).unwrap().unwrap();
}

#[test]
fn a_past_conversation_is_found_and_gone_on_with() {
    with_stand_in(
        module_path!(),
        "a_past_conversation_is_found_and_gone_on_with",
        |root| {
            let _serial_guard = acquire_visual_test_lock();
            let work = root.join("work");
            let gone = work.join("gone");
            std::fs::create_dir_all(&gone).unwrap();
            let (server, endpoint) = start_server();
            let mut client = ClientConnection::connect_overview(&endpoint, "chat-test").unwrap();
            converse(&mut client, &work, work.clone(), "Fix the login redirect");
            converse(&mut client, &work, gone.clone(), "Upgrade Vite to 7");
            remove_test_directory(&gone);

            let mut cx = TestAppContext::single();
            let (view, window, _server) = gui(&mut cx, server, endpoint);
            new_workspace(window, &view, &work);
            wait_for_panes(window, &view, |panes| panes.len() == 1);
            settle_sidebars(window, &view);
            let find = |window: &mut VisualTestContext, words: &str| {
                // The dialog that has closed is drawn, rows and all, until it has faded.
                assert!(wait_until(window, |window| {
                    draw(window);
                    window.debug_bounds("past-conversations").is_none()
                }));
                click(window, "new-tab-menu");
                press(window, "down down down enter");
                window.simulate_input(words);
                let found = wait_until(window, |window| {
                    draw(window);
                    window.debug_bounds("past-conversation-0-0").is_some()
                        && window.debug_bounds("past-conversation-0-1").is_none()
                });
                assert!(found, "{words}");
            };

            find(window, "login");
            press(window, "enter");
            wait_for_panes(window, &view, |panes| {
                matches!(panes, [chat] if is_chat_in(chat, AgentKind::Claude, &work)
                && chat.chat().unwrap().session_id.is_some())
            });
            let (_, login) = presented(window, &view);
            assert_eq!(tabs(window, &view), 2);

            // Its folder is gone, so it goes on in the Workspace's, once the user says so.
            find(window, "vite");
            press(window, "enter");
            window.update(|window, cx| {
                window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
            });
            wait_for_panes(window, &view, |panes| {
                matches!(panes, [chat] if chat.id() != login
                && is_chat_in(chat, AgentKind::Claude, &work))
            });
            assert_eq!(tabs(window, &view), 3);

            find(window, "login");
            assert!(window.debug_bounds("past-conversation-open").is_some());
            press(window, "enter");
            wait_for_panes(
                window,
                &view,
                |panes| matches!(panes, [chat] if chat.id() == login),
            );
            assert_eq!(tabs(window, &view), 3, "it is open already");

            window.update(|_, cx| {
                view.update(cx, |this, _| {
                    this.send_layout(LayoutCommand::ClosePane { pane_id: login })
                })
            });
            assert!(wait_until(window, |window| tabs(window, &view) == 2));
            draw(window);
            find(window, "login");
            press(window, &format!("{SECONDARY}-enter"));
            wait_for_panes(
                window,
                &view,
                |panes| matches!(panes, [shell] if shell.is_terminal() && shell.agent_resume().is_some()),
            );
            assert_eq!(tabs(window, &view), 3);
            assert!(window.read(|app| view.read(app).last_error.is_none()));
        },
    );
}

/// Waits for a Workspace's one Pane that is what `is` says.
#[track_caller]
fn wait_for_workspace_of(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    is: impl Fn(&condr_core::Pane) -> bool,
) {
    let mut seen = Vec::new();
    let found = wait_until(window, |window| {
        window.read(|app| {
            let session = view.read(app).active_session().unwrap();
            let workspaces = session.workspaces().iter();
            seen = workspaces
                .map(|workspace| workspace.tabs()[0].panes().to_vec())
                .collect();
            seen.iter()
                .any(|panes| matches!(&panes[..], [pane] if is(pane)))
        })
    });
    let error = window.read(|app| view.read(app).last_error.clone());
    assert!(found, "{seen:?} {error:?}");
}

#[test]
fn a_new_worktree_is_what_the_setting_says_or_what_is_chosen() {
    let name = "a_new_worktree_is_what_the_setting_says_or_what_is_chosen";
    with_stand_in(module_path!(), name, |root| {
        let _serial_guard = acquire_visual_test_lock();
        let work = root.join("work");
        run_git(&work, ["init", "--initial-branch", "main"]);
        run_git(&work, ["config", "user.name", "Condr Tests"]);
        run_git(&work, ["config", "user.email", "condr@example.invalid"]);
        run_git(&work, ["commit", "--allow-empty", "-m", "initial"]);
        let mut cx = TestAppContext::single();
        let (server, endpoint) = start_server();
        let (view, window, _server) = gui(&mut cx, server, endpoint);
        new_workspace(window, &view, &work);
        assert!(wait_until(window, |window| window.read(|app| {
            let view = view.read(app);
            let connection = view.connection(1).unwrap();
            view.presented().is_some() && !connection.model.workspace_git().is_empty()
        })));
        let parent = presented(window, &view).0;
        // It starts with what a new Tab opens as.
        let create = |window: &mut VisualTestContext, branch: &str, other: Option<&'static str>| {
            window.update(|window, cx| {
                view.update(cx, |this, cx| {
                    this.prompt_create_worktree_on(1, parent, None, window, cx)
                });
            });
            window.run_until_parked();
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
            if let Some(other) = other {
                click(window, other);
            }
            click(window, "dialog-primary-action");
        };
        let terminal_in = |window: &mut VisualTestContext, name: &'static str| {
            wait_for_workspace_of(window, &view, |pane| {
                pane.is_terminal() && pane.cwd().is_some_and(|cwd| cwd.ends_with(name))
            });
        };
        let chat_in = |window: &mut VisualTestContext, name: &'static str| {
            wait_for_workspace_of(window, &view, |pane| {
                pane.chat().is_some_and(|chat| {
                    chat.agent == AgentKind::Claude && chat.directory.ends_with(name)
                })
            });
        };
        create(window, "a-terminal", None);
        terminal_in(window, "a-terminal");
        create(window, "a-chosen-chat", Some("new-worktree-opens-chat"));
        chat_in(window, "a-chosen-chat");
        new_tabs_open(window, &view, OpensAs::Chat);
        create(window, "a-chat", None);
        chat_in(window, "a-chat");
        create(
            window,
            "a-chosen-terminal",
            Some("new-worktree-opens-terminal"),
        );
        terminal_in(window, "a-chosen-terminal");
    });
}

#[test]
fn a_task_starts_in_a_chat() {
    with_stand_in(module_path!(), "a_task_starts_in_a_chat", |root| {
        let _serial_guard = acquire_visual_test_lock();
        let mut cx = TestAppContext::single();
        let (server, endpoint) = start_server();
        let mut cli = ClientConnection::connect_overview(&endpoint, "cli").unwrap();
        let (view, window, _server) = gui(&mut cx, server, endpoint);
        let work = root.join("work");
        new_workspace(window, &view, &work);
        wait_for_panes(window, &view, |panes| panes.len() == 1);
        let task = create_task(&mut cli, "Fix the login redirect", None);
        assert!(wait_until(window, |window| window.read(|app| {
            let tasks = view.read(app).connection(1).unwrap().model.tasks();
            tasks.is_some_and(|tasks| tasks.contains_key(&task))
        })));
        window.update(|window, cx| view.update(cx, |this, cx| this.toggle_tasks(window, cx)));
        draw(window);
        open_form(window, &view, task);
        assert!(wait_until(window, |window| {
            draw(window);
            window.debug_bounds("task-start-opens-chat").is_some()
        }));
        click(window, "task-start-opens-chat");
        click(window, "task-start-button");
        assert!(
            wait_until(window, |window| window.read(|app| {
                let session = view.read(app).active_session().unwrap();
                let tabs = session.workspaces()[0].tabs().iter();
                let mut panes = tabs.flat_map(|tab| tab.panes());
                panes.any(|pane| is_chat_in(pane, AgentKind::Claude, &work))
            })),
            "{:?}",
            window.read(|app| view.read(app).last_error.clone())
        );
    });
}
