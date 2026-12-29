//! Enter in a dialog presses the button that has the focus, and where the focus starts.

use super::*;
use crate::widgets::choice::{Choice, ChoiceStyle, open_choice};
use crate::widgets::dialogs::{DangerConfirm, ModalDialogs as _, confirm_danger, open_form_dialog};
use gpui_kit::component::button::Button;
use gpui_kit::{App, IntoElement as _, Window};

type Pressed = Rc<RefCell<Vec<&'static str>>>;

/// Opens a dialog, presses `keys` and gives what ran; the dialog has closed.
fn ran(
    window: &mut VisualTestContext,
    keys: &[&'static str],
    open: impl FnOnce(Pressed, &mut Window, &mut App),
) -> Vec<&'static str> {
    let pressed = Pressed::default();
    window.update(|window, cx| open(pressed.clone(), window, cx));
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.run_until_parked();
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    for key in keys {
        press_key(window, key);
    }
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    pressed.take()
}

#[test]
fn enter_presses_the_focused_button_of_a_dialog() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let owner = view.downgrade();

    // What cannot be undone starts on Cancel.
    let danger = |pressed: Pressed, window: &mut Window, cx: &mut App| {
        confirm_danger(
            owner.clone(),
            DangerConfirm::new("Close Pane?", "It stops.", "Close"),
            move |_, _, _| pressed.borrow_mut().push("close"),
            window,
            cx,
        );
    };
    assert!(ran(window, &["enter"], danger).is_empty());
    assert_eq!(ran(window, &["tab", "enter"], danger), ["close"]);

    // Anything else starts on what it is about.
    let run = |pressed: Pressed, window: &mut Window, cx: &mut App| {
        window.open_alert(cx, move |alert, _, _| {
            let pressed = pressed.clone();
            alert.confirm().title("Run?").on_ok(move |_, _, _| {
                pressed.borrow_mut().push("run");
                true
            })
        });
    };
    assert_eq!(ran(window, &["enter"], run), ["run"]);
    assert!(ran(window, &["shift-tab", "enter"], run).is_empty());

    // Unsaved text is not dropped by Enter alone, wherever Discard stands.
    let unsaved = |pressed: Pressed, window: &mut Window, cx: &mut App| {
        let choices = ["discard", "cancel", "save"].map(|id| {
            let pressed = pressed.clone();
            Choice::<Condr>::new(id, id, ChoiceStyle::Plain, true, move |_, _, _| {
                pressed.borrow_mut().push(id)
            })
        });
        let (title, description) = ("Save?".into(), "Unsaved.".into());
        open_choice(
            owner.clone(),
            title,
            description,
            choices.into(),
            window,
            cx,
        );
    };
    assert_eq!(ran(window, &["enter"], unsaved), ["cancel"]);
    assert_eq!(ran(window, &["tab", "enter"], unsaved), ["save"]);

    // Enter on a button in a form, or on its Cancel, does not submit the form.
    let form = |pressed: Pressed, window: &mut Window, cx: &mut App| {
        open_form_dialog::<String>(
            "Rename".into(),
            "Rename".into(),
            cx.new(|_| None),
            {
                let pressed = pressed.clone();
                move |_, _| {
                    let pressed = pressed.clone();
                    Button::new("more")
                        .on_click(move |_, _, _| pressed.borrow_mut().push("more"))
                        .into_any_element()
                }
            },
            move |_, _| {
                pressed.borrow_mut().push("submit");
                Ok(())
            },
            window,
            cx,
        );
    };
    assert_eq!(ran(window, &["enter", "tab", "enter"], form), ["more"]);
    assert_eq!(ran(window, &["tab", "tab", "enter"], form), ["submit"]);
}
