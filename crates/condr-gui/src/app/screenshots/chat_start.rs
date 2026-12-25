//! How a Chat is started (ADR 0115): each state in dark and light, in English and Chinese.
//! Nothing the GUI sends from here on reaches a Server.

use super::super::search::{OpenSearch, Page};
use super::*;
use condr_core::{ChatContent, PaneContent};

/// `⌄` beside `+`, with one Tab open.
const NEW_TAB_MENU: Point<Pixels> = point(px(383.), px(17.));
/// The Pane header's menu, beside the right sidebar.
const PANE_MENU: Point<Pixels> = point(px(893.), px(58.));

pub(super) fn run(
    cx: &mut VisualTestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Condr>,
    directory: &std::path::Path,
) {
    let (outgoing, _sent) = std::sync::mpsc::channel();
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
            this.connection_mut(1).unwrap().new_chats.supported = supported;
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
    installed(cx, &[AgentKind::OpenCode]);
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
}
