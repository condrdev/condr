//! The composer's frame: its images, its row of buttons, and the key that leads to it.

use super::*;
use crate::app::FocusChat;
use condr_core::chat::ContextUse;
use condr_core::protocol::LayoutRequest;

/// The composer's one image, once it was read.
fn attach_one(window: &mut VisualTestContext, view: &Entity<Condr>, pane: PaneId) {
    let directory = TestDirectory::new("chat-image");
    let picture = directory.0.join("shot.png");
    image::RgbaImage::new(64, 64).save(&picture).unwrap();
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.attach_dropped_images(1, pane, vec![picture], cx);
        });
    });
    assert!(wait_until(window, |window| {
        draw(window);
        matches!(&written(window, view, pane)[..], [MessagePart::Image(image)] if !image.mime.is_empty())
    }));
}

/// Has the Device be lost for a moment, in which its Panes stay as they are, or back.
fn set_lost(window: &mut VisualTestContext, view: &Entity<Condr>, lost: bool) {
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection_mut(1).unwrap();
            connection.status = if lost {
                ConnectionStatus::Disconnected
            } else {
                ConnectionStatus::Connected
            };
            // Later than now, so that the moment does not pass while this machine is busy.
            let later = lost.then(|| Instant::now() + Duration::from_secs(3600));
            connection.reconnect_deadline = later;
            connection.disconnected_at = later;
            cx.notify();
        });
    });
    draw(window);
}

/// The buttons on an image lie over what opens it, and their clicks open nothing.
#[test]
fn a_button_on_an_image_does_not_open_the_image() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let _received = capture_outgoing(window, &view);
    show(window, &view, pane, &Sample::new());

    // It waits for its Device, and can be opened and taken away meanwhile.
    set_lost(window, &view, true);
    attach_one(window, &view, pane);
    click(window, "chat-attached-image");
    assert!(wait_until(window, |window| shows(
        window,
        "chat-image-large"
    )));
    window.simulate_keystrokes("escape");
    assert!(wait_until(window, |window| !shows(
        window,
        "chat-image-large"
    )));
    let image = window.debug_bounds("chat-attached-image").unwrap();
    let remove = point(image.right() - px(10.), image.top() + px(10.));
    window.simulate_mouse_move(remove, None, Modifiers::default());
    draw(window);
    window.simulate_click(remove, Modifiers::default());
    assert!(!shows(window, "chat-image-large"));
    assert_eq!(written(window, &view, pane), []);
    assert!(!shows(window, "chat-attached-image"));

    // The Server has no such Chat to take it, so it can be sent again.
    set_lost(window, &view, false);
    attach_one(window, &view, pane);
    let failure = |window: &mut VisualTestContext| {
        draw(window);
        let chat = window.read(|app| view.read(app).chat_view(1, pane).unwrap().clone());
        chat.read_with(window, |chat, _| chat.upload_failure())
    };
    assert!(wait_until(window, |window| failure(window).is_some()));
    let first = failure(window);
    // Nor had it the picture, asked for while the file was read here; that takes none away.
    let chat = window.read(|app| view.read(app).chat_view(1, pane).unwrap().clone());
    assert!(!chat.read_with(window, |chat, _| chat.picture_failed()));
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let nowhere = std::env::temp_dir().join("condr-no-such-server");
            let connection = this.connection_mut(1).unwrap();
            connection.endpoint = Endpoint::Local(nowhere);
            connection.forwards = Default::default();
        });
    });
    click(window, "chat-attached-image");
    assert!(
        wait_until(window, |window| failure(window)
            .is_some_and(|again| Some(again) != first)),
        "it was sent again: {first:?}"
    );
    assert!(!shows(window, "chat-image-large"));
}

/// In a narrow Pane the names give way, and the buttons stay in one row inside the frame.
#[test]
fn the_buttons_stay_in_one_row_however_long_their_names() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    window.simulate_resize(size(px(680.), px(700.)));
    let mut sample = Sample::new();
    let long = "A name that goes on and on ".repeat(6);
    for model in &mut sample.offer.models {
        model.label = long.clone();
    }
    for mode in &mut sample.offer.modes {
        mode.label = long.clone();
    }
    // An empty Chat has its Agent to choose, and no context yet.
    for (empty, choices) in [
        (true, ["chat-agent", "chat-model", "chat-mode"]),
        (false, ["chat-model", "chat-mode", "chat-context"]),
    ] {
        sample.state.empty = empty;
        sample.state.context = (!empty).then_some(ContextUse {
            used: 84_000,
            total: 200_000,
        });
        show(window, &view, pane, &sample);
        let frame = window.debug_bounds("chat-composer").unwrap();
        assert!(frame.size.width < px(420.), "{frame:?}");
        let middle = window.debug_bounds("chat-send").unwrap().center().y;
        let mut end = frame.left();
        for selector in ["chat-add"].into_iter().chain(choices).chain(["chat-send"]) {
            let button = window.debug_bounds(selector).expect(selector);
            assert!(button.left() >= end, "{selector}: {button:?} after {end:?}");
            assert!((button.center().y - middle).abs() < px(1.), "{selector}");
            assert!(button.size.width >= px(20.), "{selector}: {button:?}");
            end = button.right();
        }
        assert!(end < frame.right());
    }
}

/// The Workspace's Tab with a Chat and, beside it, a terminal; and what is sent from now on.
fn chat_and_terminal(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
) -> (PaneId, PaneId, Receiver<ClientMessage>) {
    let chat = workspace_with_a_pane(window, view);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::SplitPane {
                focus: false,
                pane_id: chat,
                direction: SplitDirection::Horizontal,
            });
        });
    });
    let mut terminal = None;
    assert!(wait_until(window, |window| {
        terminal = window.read(|app| {
            let tab = view.read(app).active_session()?.tab_for_pane(chat)?;
            let mut panes = tab.panes().iter().map(|pane| pane.id());
            panes.find(|pane| *pane != chat)
        });
        terminal.is_some_and(|terminal| shows(window, terminal_selector(terminal)))
    }));
    let terminal = terminal.unwrap();
    let sent = capture_outgoing(window, view);
    show(window, view, chat, &Sample::new());
    (chat, terminal, sent)
}

fn select(window: &mut VisualTestContext, view: &Entity<Condr>, pane: PaneId) {
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.select_pane(1, pane, window, cx));
    });
    draw(window);
}

fn has_keyboard(window: &mut VisualTestContext, view: &Entity<Condr>, chat: PaneId) -> bool {
    draw(window);
    window.update(|window, cx| view.read(cx).focused_chat(window, cx)) == Some((1, chat))
}

fn bind_focus_chat(window: &mut VisualTestContext, view: &Entity<Condr>, keys: &[&str]) {
    let keys = keys.iter().map(|key| (*key).into()).collect();
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let keys = toml::Value::Array(keys);
            this.keybindings.insert("focus-chat".into(), keys);
            this.apply_keymap(cx);
        });
    });
}

/// ADR 0115, "The composer": the key gives the Chat of the Tab the keyboard from another
/// Pane, except that a terminal keeps Ctrl+L.
#[test]
fn a_key_leads_to_the_chat_of_the_tab() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let (chat, terminal, sent) = chat_and_terminal(window, &view);

    select(window, &view, terminal);
    assert!(!has_keyboard(window, &view, chat));
    window.dispatch_action(FocusChat);
    assert!(has_keyboard(window, &view, chat));
    window.simulate_input("at once");
    assert_eq!(written(window, &view, chat), text("at once"));

    // Ctrl+L everywhere, as it is on Windows and Linux.
    bind_focus_chat(window, &view, &["ctrl-l"]);
    select(window, &view, terminal);
    sent.try_iter().for_each(drop);
    window.simulate_keystrokes("ctrl-l");
    assert!(!has_keyboard(window, &view, chat));
    let typed = |message: ClientMessage| {
        matches!(message, ClientMessage::Terminal { pane_id, command: TerminalCommand::Key { .. }, .. }
            if pane_id == terminal)
    };
    assert!(sent.try_iter().any(typed), "the terminal clears itself");
    window.update(|window, cx| window.blur(cx));
    draw(window);
    window.simulate_keystrokes("ctrl-l");
    assert!(has_keyboard(window, &view, chat));
}

/// The key is beside the empty text while the keyboard is elsewhere, and only where it works.
#[test]
fn the_empty_text_shows_the_key_that_leads_to_it() {
    const KEY: &str = "chat-focus-key";
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let (chat, terminal, _sent) = chat_and_terminal(window, &view);
    bind_focus_chat(window, &view, &["alt-l"]);
    let has_keyboard_in_text = |window: &mut VisualTestContext| {
        window.update(|window, cx| {
            let chat = view.read(cx).chat_view(1, chat).unwrap().read(cx);
            chat.focus_handle(cx).is_focused(window)
        })
    };
    assert!(!shows(window, KEY), "the keyboard is here");
    for button in ["chat-add", "chat-model"] {
        click(window, button);
        assert!(!has_keyboard_in_text(window), "{button} has a menu");
        assert!(!shows(window, KEY), "the menu of {button} is open");
        window.simulate_keystrokes("escape");
    }

    select(window, &view, terminal);
    assert!(shows(window, KEY));
    window.simulate_keystrokes("alt-l");
    assert!(has_keyboard(window, &view, chat));
    assert!(!shows(window, KEY));

    window.simulate_input("x");
    select(window, &view, terminal);
    assert!(!shows(window, KEY), "something is written");
    select(window, &view, chat);
    window.simulate_keystrokes("backspace");
    select(window, &view, terminal);
    assert!(shows(window, KEY));

    // The terminal is drawn anew, and has the keyboard from its first frame.
    for page in [ContentPage::Settings, ContentPage::Workspace] {
        window.update(|window, cx| {
            view.update(cx, |this, cx| this.show_page(page, window, cx));
        });
        draw(window);
    }
    assert!(shows(window, "chat-composer"));
    assert!(shows(window, KEY));

    // The terminal clears its screen with this one.
    bind_focus_chat(window, &view, &["ctrl-l"]);
    assert!(!shows(window, KEY));
    window.update(|window, cx| window.blur(cx));
    assert!(shows(window, KEY));
    click(window, KEY);
    assert!(has_keyboard(window, &view, chat));
    assert!(!shows(window, KEY));

    bind_focus_chat(window, &view, &[]);
    window.update(|window, cx| window.blur(cx));
    assert!(!shows(window, KEY), "there is no key");
}

/// Of two Chats in a Tab the one the key leads to shows it: the last with the keyboard.
#[test]
fn one_chat_of_a_tab_shows_the_key() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let (left, right, _sent) = chat_and_terminal(window, &view);
    show(window, &view, right, &Sample::new());
    bind_focus_chat(window, &view, &["ctrl-l"]);
    let keys = [left, right, left].map(|chat| {
        select(window, &view, chat);
        window.update(|window, cx| window.blur(cx));
        draw(window);
        let key = window.debug_bounds("chat-focus-key").unwrap();
        window.simulate_keystrokes("ctrl-l");
        assert!(has_keyboard(window, &view, chat));
        key.left()
    });
    assert_eq!(keys[0], keys[2]);
    assert!(keys[0] < keys[1], "{keys:?}");
}

/// What the Server answers a zoom with: `pane` has it, and the focus.
fn zoomed(window: &mut VisualTestContext, view: &Entity<Condr>, pane: PaneId) {
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection_mut(1).unwrap();
            let mut session = connection.session().unwrap().clone();
            assert!(session.focus_pane(pane));
            connection
                .put_event(SessionEvent::LayoutChanged {
                    snapshot: session.snapshot(),
                    zoomed_panes: vec![pane],
                })
                .unwrap();
            this.rebuild_dock(window, cx);
            cx.notify();
        });
    });
    window.run_until_parked();
    draw(window);
}

/// A Chat behind a zoomed Pane takes the zoom to be seen, and the keyboard once it is there.
#[test]
fn the_key_leads_to_a_chat_behind_a_zoomed_pane() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let (chat, terminal, sent) = chat_and_terminal(window, &view);
    select(window, &view, terminal);
    zoomed(window, &view, terminal);
    // As one that was never on screen.
    window.update(|window, cx| {
        let content = ChatContent::new(AgentKind::Claude, empty_root());
        view.update(cx, |this, cx| this.put_chat(1, chat, content, window, cx));
    });
    draw(window);
    assert!(!shows(window, "chat-composer"));
    sent.try_iter().for_each(drop);

    window.dispatch_action(FocusChat);
    let zooms = |message: ClientMessage| match message {
        ClientMessage::Call(Call {
            request:
                Request::Layout(LayoutRequest::ApplyLayout(LayoutCommand::TogglePaneZoom { pane_id })),
            ..
        }) => Some(pane_id),
        _ => None,
    };
    assert_eq!(
        sent.try_iter().filter_map(zooms).collect::<Vec<_>>(),
        [chat]
    );
    zoomed(window, &view, chat);
    assert!(shows(window, "chat-composer"));
    assert!(has_keyboard(window, &view, chat));
}

/// Without a Chat in the Tab the keyboard goes back to its Pane, and to no other Tab.
#[test]
fn the_key_goes_back_to_the_pane_of_a_tab_without_a_chat() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    window.update(|window, cx| window.blur(cx));
    draw(window);
    let has_keyboard = |window: &mut VisualTestContext| {
        draw(window);
        window.update(|window, cx| {
            let focus = view.read(cx).pane_focus(1, pane, cx).unwrap();
            focus.contains_focused(window, cx)
        })
    };
    assert!(!has_keyboard(window));
    window.dispatch_action(FocusChat);
    assert!(has_keyboard(window));
}

/// What a Chat says follows the interface's font size; a command's output and a diff, the
/// code's.
#[test]
fn a_chat_follows_the_font_sizes() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    window.simulate_resize(size(px(1000.), px(700.)));
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    sample.tool(ToolCategory::Run, "ls", |tool| tool.output = "one".into());
    let ran = show(window, &view, pane, &sample);
    click(window, "chat-step");
    let measure = |window: &mut VisualTestContext| {
        settle(window, &ran);
        ["chat-model", "chat-output"].map(|selector| {
            let bounds = window.debug_bounds(selector).expect(selector);
            f32::from(bounds.size.height)
        })
    };
    let resize = |window: &mut VisualTestContext, font_use, size| {
        let font = FontSetting {
            size,
            ..FontSetting::default()
        };
        window.update(|_, cx| view.update(cx, |this, cx| this.set_font(font_use, font, cx)));
    };
    let [button, output] = measure(window);

    resize(window, FontUse::Code, 21.);
    let [same, larger] = measure(window);
    assert_eq!(same, button);
    assert!(larger > output + 7., "{larger} from {output}");

    resize(window, FontUse::Code, 14.);
    resize(window, FontUse::Interface, 21.);
    let [larger, padded] = measure(window);
    assert!((larger - button * 1.5).abs() < 1., "{larger} from {button}");
    // Only the space around the output's one line grew, which is 8 px above it and 12 below.
    assert!((padded - output - 10.).abs() < 1., "{padded} from {output}");
}
