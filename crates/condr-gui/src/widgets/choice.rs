//! A dialog that must be answered by one of its buttons: unsaved text is never dropped by a
//! click beside it or Escape.

use super::dialogs::{DialogButtons as _, ModalDialogs as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

#[derive(Clone, Copy)]
pub(crate) enum ChoiceStyle {
    Primary,
    Danger,
    Plain,
}

/// What a button does on `T`, the entity that opened the dialog.
type Act<T> = Rc<dyn Fn(&mut T, &mut Window, &mut Context<T>)>;

/// A button of the dialog, and what it does on `T`, the entity that opened it.
pub(crate) struct Choice<T: 'static> {
    /// Names the button's debug selector, which the translated label cannot.
    id: &'static str,
    label: SharedString,
    style: ChoiceStyle,
    enabled: bool,
    act: Act<T>,
}

impl<T: 'static> Choice<T> {
    pub(crate) fn new(
        id: &'static str,
        label: impl Into<SharedString>,
        style: ChoiceStyle,
        enabled: bool,
        act: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
    ) -> Self {
        Self {
            id,
            label: label.into(),
            style,
            enabled,
            act: Rc::new(act),
        }
    }
}

/// Opens the dialog with `choices`, each run on `owner` once the dialog has closed. The focus
/// starts on the first that is not "discard", so Enter alone never drops what was written.
pub(crate) fn open_choice<T: 'static>(
    owner: WeakEntity<T>,
    title: String,
    description: String,
    choices: Vec<Choice<T>>,
    window: &mut Window,
    cx: &mut App,
) {
    let choices = Rc::new(choices);
    window.defer(cx, move |window, cx| {
        let start_focus = cx.focus_handle();
        let start = choices
            .iter()
            .position(|choice| choice.enabled && choice.id != "discard");
        let focus = start_focus.clone();
        window.open_modal(cx, move |dialog, _, _| {
            let mut footer = DialogFooter::new();
            for (index, choice) in choices.iter().enumerate() {
                let owner = owner.clone();
                let act = choice.act.clone();
                let id = choice.id;
                let button = Button::new(("file-choice", index))
                    .debug_selector(move || format!("file-choice-{id}"))
                    .label(choice.label.clone())
                    .disabled(!choice.enabled)
                    .when(start == Some(index), |this| this.track_focus(&focus))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let _ = owner.update(cx, |this, cx| act(this, window, cx));
                    });
                footer = footer.child(match choice.style {
                    ChoiceStyle::Primary => button.primary(),
                    ChoiceStyle::Danger => button.danger(),
                    ChoiceStyle::Plain => button,
                });
            }
            let description = description.clone();
            dialog
                .title(title.clone())
                .overlay_closable(false)
                .keyboard(false)
                .close_button(false)
                .content(move |content, _, cx| {
                    content.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(description.clone()),
                    )
                })
                .footer(footer.takes_enter())
                // Only a choice closes it: Enter with the focus on no button would leave the
                // question unanswered.
                .on_ok(|_, _, _| false)
        });
        if start.is_some() {
            start_focus.focus(window, cx);
        }
    });
}
