//! Dialogs as every feature opens them: on the menus' surface (ADR 0090), a confirmation
//! before what cannot be undone, a form with its refusal under the field it is about.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::{AlertDialog, Cancel, Confirm, Dialog, DialogFooter};
use gpui_kit::*;
use rust_i18n::t;
use std::rc::Rc;

/// Every modal dialog the GUI opens goes through these rather than Kit's `open_dialog` and
/// `open_alert_dialog`: on the menus' `popover` surface, not Kit's pane colour, so it stands
/// off the window its scrim dims (ADR 0090).
pub(crate) trait ModalDialogs {
    fn open_modal(
        &mut self,
        cx: &mut App,
        build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
    );
    fn open_alert(
        &mut self,
        cx: &mut App,
        build: impl Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static,
    );
}

impl ModalDialogs for Window {
    fn open_modal(
        &mut self,
        cx: &mut App,
        build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
    ) {
        self.open_dialog(cx, move |dialog, window, cx| {
            let surface = cx.theme().popover;
            build(dialog.bg(surface), window, cx)
        });
    }

    fn open_alert(
        &mut self,
        cx: &mut App,
        build: impl Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static,
    ) {
        self.open_alert_dialog(cx, move |alert, window, cx| {
            let surface = cx.theme().popover;
            build(alert.bg(surface), window, cx)
        });
    }
}

/// What a confirmation before an action that cannot be undone says. A name in the title
/// sits in curly quotes.
pub(crate) struct DangerConfirm {
    pub(crate) title: String,
    pub(crate) description: String,
    /// The red button, named for the action: "Delete", not "OK".
    pub(crate) ok: SharedString,
    pub(crate) cancel: SharedString,
}

impl DangerConfirm {
    pub(crate) fn new(
        title: impl Into<String>,
        description: impl Into<String>,
        ok: impl Into<SharedString>,
    ) -> Self {
        Self {
            title: title.into(),
            description: description.into(),
            ok: ok.into(),
            cancel: t!("dialogs.cancel").into(),
        }
    }
}

/// Asks before an action that cannot be undone, then runs `on_ok` on `owner` and closes.
/// It takes the owner rather than the entity itself so the Settings window opens it the
/// same way.
pub(crate) fn confirm_danger<T: 'static>(
    owner: WeakEntity<T>,
    confirm: DangerConfirm,
    on_ok: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let on_ok = Rc::new(on_ok);
    window.defer(cx, move |window, cx| {
        window.open_alert(cx, move |alert, _, _| {
            let owner = owner.clone();
            let on_ok = on_ok.clone();
            alert
                .confirm()
                .title(confirm.title.clone())
                .description(confirm.description.clone())
                .ok_text(confirm.ok.clone())
                .ok_variant(ButtonVariant::Danger)
                .cancel_text(confirm.cancel.clone())
                .on_ok(move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| on_ok(this, window, cx));
                    true
                })
        });
    });
}

/// A dialog around a form: Cancel and `ok_text` under it, and `ok_text` or Enter runs
/// `submit`. A refusal keeps the dialog and what was typed, and lands in `error`, which
/// `content` shows under the field it is about.
pub(crate) fn open_form_dialog<E: 'static>(
    title: SharedString,
    ok_text: SharedString,
    error: Entity<Option<E>>,
    content: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    submit: impl Fn(&mut Window, &mut App) -> Result<(), E> + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let content = Rc::new(content);
    let submit = Rc::new(submit);
    window.open_modal(cx, move |dialog, _, _| {
        let (content, submit, error) = (content.clone(), submit.clone(), error.clone());
        let ok_text = ok_text.clone();
        dialog
            .title(title.clone())
            .content(move |body, window, cx| body.child(content(window, cx)))
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("dialog-cancel")
                            .debug_selector(|| "dialog-cancel".into())
                            .label(t!("dialogs.cancel"))
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(Cancel), cx)),
                    )
                    .child(
                        Button::new("dialog-primary-action")
                            .debug_selector(|| "dialog-primary-action".into())
                            .primary()
                            .label(ok_text)
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(Confirm { secondary: false }), cx)
                            }),
                    ),
            )
            .on_ok(move |_, window, cx| {
                let result = submit(window, cx);
                let accepted = result.is_ok();
                error.update(cx, |error, cx| {
                    *error = result.err();
                    cx.notify();
                });
                accepted
            })
    });
}

/// Why a typed folder name does not hold, in the interface's language; the Server's
/// refusal of one stays in its own words.
pub(crate) fn directory_name_error(error: condr_core::DirectoryNameError) -> String {
    use condr_core::DirectoryNameError;
    match error {
        DirectoryNameError::Empty => t!("dialogs.enter_name"),
        DirectoryNameError::Dots => t!("dialogs.directory_name.dots"),
        DirectoryNameError::Characters => t!("dialogs.directory_name.characters"),
        DirectoryNameError::TrailingDotOrSpace => t!("dialogs.directory_name.trailing"),
        DirectoryNameError::Reserved(name) => t!("dialogs.directory_name.reserved", name = name),
    }
    .into_owned()
}

/// A form's refusal, in red under the field it is about.
pub(crate) fn field_error(error: Option<String>, cx: &App) -> Option<Div> {
    error.map(|error| {
        div()
            .debug_selector(|| "field-error".into())
            .text_sm()
            .text_color(cx.theme().danger)
            .child(error)
    })
}
