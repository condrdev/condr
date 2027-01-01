//! How a Chat is started and the Past conversations dialog (ADR 0115): each state in dark
//! and light, in English and Chinese. The Server's answers are staged, so no agent CLI
//! runs, and nothing the GUI sends from here on reaches a Server.

use super::super::search::{OpenSearch, Page};
use super::*;
use condr_core::protocol::{
    Answer, Call, ChatRequest, Conversations, Failure, PastConversation, Request,
};
use condr_core::{ChatContent, PaneContent};
use jiff::{ToSpan as _, ZonedDateTime};
use std::sync::mpsc::Receiver;

/// `⌄` beside `+`, with one Tab open.
const NEW_TAB_MENU: Point<Pixels> = point(px(383.), px(17.));
/// The Pane header's menu, beside the right sidebar.
pub(super) const PANE_MENU: Point<Pixels> = point(px(893.), px(58.));

pub(super) fn run(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    directory: &std::path::Path,
) {
    let (outgoing, sent) = std::sync::mpsc::channel();
    cx.update(super::super::startup::bind_keys);
    update(cx, window, view, move |this, _, cx| {
        this.connection_mut(1).unwrap().capture_outgoing(outgoing);
        cx.notify();
    });
    let installed = |cx: &mut VisualTestAppContext, agents: &'static [AgentKind]| {
        update(cx, window, view, move |this, _, cx| {
            this.connection_mut(1).unwrap().agents.on_path = Some(agents.to_vec());
            cx.notify();
        });
    };
    let supported = |cx: &mut VisualTestAppContext, supported: bool| {
        update(cx, window, view, move |this, _, cx| {
            let connection = this.connection_mut(1).unwrap();
            connection.chats.supported = supported;
            connection.groups.supported = supported;
            cx.notify();
        });
    };
    let each = |cx: &mut VisualTestAppContext, name: &str, show: &dyn Fn(&mut _)| {
        each_look(cx, window, view, directory, name, &|cx| {
            // Afresh each time: a menu keeps the words it opened with.
            cx.simulate_keystrokes(window, "escape");
            close_dialog(cx, window);
            show(cx);
        });
        cx.simulate_keystrokes(window, "escape");
        close_dialog(cx, window);
    };
    let click = |cx: &mut VisualTestAppContext, at| {
        cx.simulate_click(window, at, Modifiers::default());
        settle(cx, window);
    };

    // The staged Chats before this turned it off.
    supported(cx, true);
    installed(cx, &[AgentKind::Claude, AgentKind::Codex]);
    each(cx, "13a-new-tab-menu", &|cx| click(cx, NEW_TAB_MENU));
    each(cx, "13b-pane-menu", &|cx| click(cx, PANE_MENU));
    let search = |cx: &mut VisualTestAppContext| {
        update(cx, window, view, |this, window, cx| {
            let page = Page::Actions;
            this.action_open_search(&OpenSearch { page }, window, cx)
        });
        cx.simulate_input(window, "chat");
        settle(cx, window);
    };
    each(cx, "13c-search", &search);
    installed(cx, &[AgentKind::Pi]);
    each(cx, "13d-no-agent-menu", &|cx| click(cx, NEW_TAB_MENU));
    each(cx, "13e-no-agent-pane-menu", &|cx| click(cx, PANE_MENU));
    each(cx, "13f-no-agent-search", &search);
    installed(cx, &[AgentKind::Claude, AgentKind::Codex]);
    supported(cx, false);
    each(cx, "13g-old-server-menu", &|cx| click(cx, NEW_TAB_MENU));
    supported(cx, true);

    // A Tab whose Pane is a Chat, beside a terminal's.
    let workspace = cx.read(|app| view.read(app).presented().unwrap().2);
    update(cx, window, view, move |this, _, cx| {
        let connection = this.connection_mut(1).unwrap();
        let mut session = connection.session().unwrap().clone();
        let tab = session.create_tab(workspace, None).unwrap();
        let pane_id = session.tab(tab).unwrap().focused_pane().unwrap().id();
        let directory = session.workspace(workspace).unwrap().root_directory();
        let chat = ChatContent {
            agent: AgentKind::Claude,
            directory: directory.to_path_buf(),
            session_id: Some("0197".into()),
            title: Some("Fix the login redirect".into()),
            mode: None,
            model: None,
            effort: None,
            speed: None,
            ultracode: None,
            fork_of: None,
        };
        assert!(session.set_pane_content(pane_id, PaneContent::Chat(chat)));
        for event in [
            SessionEvent::LayoutChanged {
                snapshot: session.snapshot(),
                zoomed_panes: Vec::new(),
            },
            SessionEvent::TerminalTitleChanged {
                pane_id,
                title: Some("Fix the login redirect".into()),
            },
        ] {
            connection.put_event(event).unwrap();
        }
        cx.notify();
    });
    each(cx, "13h-chat-tab", &|_| {});

    past_conversations(cx, window, view, &sent, workspace, &each);
}

type Each<'a> = &'a dyn Fn(&mut VisualTestAppContext, &str, &dyn Fn(&mut VisualTestAppContext));

fn past_conversations(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    sent: &Receiver<ClientMessage>,
    workspace: WorkspaceId,
    each: Each<'_>,
) {
    let open = |cx: &mut VisualTestAppContext| {
        update(cx, window, view, move |this, window, cx| {
            this.open_past_conversations(1, Some(workspace), window, cx)
        });
        wait_for_dialog(cx, window);
    };
    let answer = |cx: &mut VisualTestAppContext, outcome: Result<Conversations, Failure>| {
        cx.advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
        let (id, request) = sent
            .try_iter()
            .filter_map(|message| match message {
                ClientMessage::Call(Call {
                    id,
                    request: Request::Chat(ChatRequest::ListConversations(query)),
                    ..
                }) => Some((id, query)),
                _ => None,
            })
            .last()
            .expect("the dialog asks for its list");
        update(cx, window, view, move |this, _, cx| {
            let generation = this.connection(1).unwrap().connect_generation;
            let answer = Answer::ListConversations {
                id,
                request,
                outcome,
            };
            this.handle_incoming(1, generation, Incoming::Answer(answer), cx);
        });
        settle(cx, window);
    };
    let page = |conversations, failures| {
        Ok(Conversations {
            conversations,
            next: None,
            failures,
        })
    };
    let codex_failed = || vec![(AgentKind::Codex, "codex app-server exited (1)".to_owned())];

    each(cx, "14a-past-loading", &open);
    each(cx, "14b-past-workspace", &|cx| {
        open(cx);
        answer(cx, page(conversations(false), Vec::new()));
        cx.simulate_keystrokes(window, "down");
    });
    each(cx, "14c-past-device-one-failed", &|cx| {
        open(cx);
        update(cx, window, view, |this, _, cx| {
            this.in_past_conversations(cx, |view, _, cx| view.list_device(true, cx));
        });
        answer(cx, page(conversations(true), codex_failed()));
    });
    each(cx, "14d-past-none", &|cx| {
        open(cx);
        answer(cx, page(Vec::new(), Vec::new()));
    });
    each(cx, "14e-past-no-match", &|cx| {
        open(cx);
        cx.simulate_input(window, "kubernetes");
        answer(cx, page(Vec::new(), Vec::new()));
    });
    each(cx, "14f-past-failed", &|cx| {
        open(cx);
        answer(
            cx,
            Err(Failure::new("io", "Permission denied (os error 13)")),
        );
    });
    each(cx, "14g-past-folder-gone", &|cx| {
        open(cx);
        let mut gone = conversations(true);
        gone.retain(|conversation| conversation.folder_missing);
        answer(cx, page(gone, Vec::new()));
        cx.simulate_keystrokes(window, "enter");
        settle(cx, window);
    });
}

/// A week's conversations: of one Workspace, one of them open, or of the `device`, one
/// whose folder is gone.
fn conversations(device: bool) -> Vec<PastConversation> {
    let noon = ZonedDateTime::now().start_of_day().unwrap() + 9.hours();
    let row = |agent, title: &str, folder: &str, branch: &str, ago: i64| PastConversation {
        agent,
        session_id: title.into(),
        title: title.into(),
        folder: folder.into(),
        folder_missing: false,
        branch: (!branch.is_empty()).then(|| branch.into()),
        updated_at: (&noon - ago.hours()).timestamp().as_millisecond() as u64,
        pane: None,
    };
    let web = "/Users/dev/src/dyson-web-monorepo";
    let mut rows = vec![
        row(AgentKind::Claude, "Fix the login redirect", web, "main", 0),
        row(
            AgentKind::Codex,
            "修复输入法的候选框位置",
            web,
            "fix/ime",
            2,
        ),
        row(
            AgentKind::Claude,
            "Why does the settings page rebuild its whole tree whenever a switch in it is flipped, and what would it take to stop that",
            web,
            "worktree/settings-rebuild",
            4,
        ),
        row(AgentKind::Claude, "Upgrade Vite to 7", web, "main", 22),
        row(AgentKind::Codex, "Write the release notes", web, "", 26),
        row(
            AgentKind::Claude,
            "Split the checkout form into steps",
            web,
            "checkout",
            75,
        ),
    ];
    if device {
        rows[1].folder = "/Users/dev/src/ime".into();
        rows[3].folder = "/Users/dev/src/worktrees/dyson-web-monorepo/vite-seven".into();
        rows[3].folder_missing = true;
    } else {
        rows[0].pane = Some(PaneId::from_u64(1));
    }
    rows
}
