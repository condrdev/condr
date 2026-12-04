//! Go Back and Go Forward (ADR 0093), from the mouse's own buttons.

use super::dock::{create_workspace, presented};
use super::*;
use gpui_kit::NavigationDirection;

fn draw(window: &mut VisualTestContext) {
    window.update(|window, cx| _ = window.draw(cx));
}

/// The mouse's back or forward button, pressed over the middle of the window: a Pane's
/// terminal is there.
fn press(window: &mut VisualTestContext, direction: NavigationDirection) {
    let position = window.update(|window, _| {
        let size = window.viewport_size();
        point(size.width / 2., size.height / 2.)
    });
    press_at(window, direction, position);
}

fn press_at(
    window: &mut VisualTestContext,
    direction: NavigationDirection,
    position: gpui_kit::Point<gpui_kit::Pixels>,
) {
    window.simulate_event(MouseDownEvent {
        button: MouseButton::Navigate(direction),
        position,
        modifiers: Modifiers::default(),
        click_count: 1,
        first_mouse: false,
    });
    window.run_until_parked();
    draw(window);
}

fn focused(window: &mut VisualTestContext, view: &Entity<Condr>, tab_id: TabId) -> Option<PaneId> {
    window.read(|app| {
        Some(
            view.read(app)
                .active_session()?
                .tab(tab_id)?
                .focused_pane()?
                .id(),
        )
    })
}

/// The mouse's back button returns through Workspaces, Settings and a jump to another
/// Pane of the same Tab, and forward goes the other way, over a Pane's header too; a
/// focus move inside a Tab only changes its place, and a closed Workspace is skipped.
#[test]
fn the_mouse_buttons_go_back_and_forward_through_what_the_window_showed() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let first_root = TestDirectory::new("back-forward-first");
    let second_root = TestDirectory::new("back-forward-second");
    let (first, first_tab, first_pane) = create_workspace(window, &view, &first_root);
    let (second, second_tab, second_pane) = create_workspace(window, &view, &second_root);
    draw(window);
    assert_eq!(presented(window, &view), Some((1, second, second_tab)));

    press(window, NavigationDirection::Back);
    assert_eq!(presented(window, &view), Some((1, first, first_tab)));
    press(window, NavigationDirection::Back);
    assert_eq!(
        presented(window, &view),
        Some((1, first, first_tab)),
        "nothing before the first place"
    );
    // A Pane's header occludes the window under it, and the button still goes.
    let header = window
        .debug_bounds(leaked_selector(format!(
            "terminal-pane-header-{}",
            first_pane.as_u64()
        )))
        .expect("the Pane's header is drawn");
    press_at(window, NavigationDirection::Forward, header.center());
    assert_eq!(presented(window, &view), Some((1, second, second_tab)));

    // Settings is a place of its own.
    window.update(|window, cx| view.update(cx, |this, cx| this.open_settings(window, cx)));
    window.run_until_parked();
    draw(window);
    let page = |window: &mut VisualTestContext| window.read(|app| view.read(app).main_view().page);
    assert_eq!(page(window), ContentPage::Settings);
    press(window, NavigationDirection::Back);
    assert_eq!(page(window), ContentPage::Workspace);
    assert_eq!(presented(window, &view), Some((1, second, second_tab)));
    press(window, NavigationDirection::Forward);
    assert_eq!(page(window), ContentPage::Settings);
    press(window, NavigationDirection::Back);

    // A split focuses its new Pane in the same place; a jump back to the first Pane, as
    // the sidebar's Agents make, is a place of its own.
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::SplitPane {
                focus: true,
                pane_id: second_pane,
                direction: SplitDirection::Horizontal,
            });
        });
    });
    assert!(wait_until(window, |window| {
        focused(window, &view, second_tab).is_some_and(|pane| pane != second_pane)
    }));
    let split_pane = focused(window, &view, second_tab).unwrap();
    draw(window);
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.select_pane(1, second_pane, window, cx));
    });
    assert!(wait_until(window, |window| {
        focused(window, &view, second_tab) == Some(second_pane)
    }));
    draw(window);
    press(window, NavigationDirection::Back);
    assert!(wait_until(window, |window| {
        focused(window, &view, second_tab) == Some(split_pane)
    }));
    draw(window);
    press(window, NavigationDirection::Forward);
    assert!(wait_until(window, |window| {
        focused(window, &view, second_tab) == Some(second_pane)
    }));
    draw(window);

    // A Workspace closed since is skipped, and forgotten.
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CloseWorkspace {
                workspace_id: first,
            });
        });
    });
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| session.workspace(first).is_none())
        })
    }));
    draw(window);
    for _ in 0..4 {
        press(window, NavigationDirection::Back);
    }
    assert_eq!(presented(window, &view), Some((1, second, second_tab)));
    assert_eq!(page(window), ContentPage::Workspace);
}
