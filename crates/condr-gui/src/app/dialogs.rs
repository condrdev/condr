use super::*;
use gpui_kit::component::dialog::{AlertDialog, Dialog};
use rust_i18n::t;

/// What the Host field lets you type: host-name and IP characters, at most 253 of them.
/// Brackets allow a literal IPv6 address; completeness is judged on Save.
pub(super) fn host_text_is_plausible(text: &str) -> bool {
    text.chars().count() <= 253
        && text.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | ':' | '[' | ']')
        })
}

/// What the Port field lets you type: nothing yet, or a number a `u16` holds. The
/// standard parser already refuses signs, letters, spaces and anything past 65535.
pub(super) fn port_text_is_plausible(text: &str) -> bool {
    text.is_empty() || text.parse::<u16>().is_ok()
}

/// Every modal dialog Condr opens goes through these rather than Kit's `open_dialog` and
/// `open_alert_dialog`: on the menus' `popover` surface, not Kit's pane colour, so it stands
/// off the window its scrim dims (ADR 0090).
pub(in crate::app) trait ModalDialogs {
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
pub(in crate::app) struct DangerConfirm {
    pub(in crate::app) title: String,
    pub(in crate::app) description: String,
    /// The red button, named for the action: "Delete", not "OK".
    pub(in crate::app) ok: SharedString,
    pub(in crate::app) cancel: SharedString,
}

impl DangerConfirm {
    pub(in crate::app) fn new(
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

/// Asks before an action that cannot be undone, then runs `on_ok` on Condr and closes.
/// It takes the owner rather than `&mut Condr` so the Settings window opens it the same way.
pub(in crate::app) fn confirm_danger(
    owner: WeakEntity<Condr>,
    confirm: DangerConfirm,
    on_ok: impl Fn(&mut Condr, &mut Window, &mut Context<Condr>) + 'static,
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

/// The one line of text a dialog asks for. [`TextPrompt::new`] is the common case: no
/// label, trimmed, everything selected.
pub(in crate::app) struct TextPrompt {
    pub(in crate::app) title: SharedString,
    pub(in crate::app) ok_text: SharedString,
    pub(in crate::app) initial: String,
    pub(in crate::app) label: Option<SharedString>,
    pub(in crate::app) placeholder: Option<SharedString>,
    /// Shown inside the field and prepended to what the user types, so a fixed scheme
    /// such as `ssh://` is never typed; typing or pasting it anyway is fine.
    pub(in crate::app) prefix: Option<&'static str>,
    pub(in crate::app) trim: bool,
    /// Lists the directories on this Device under what the field names, for a path.
    pub(in crate::app) browse: Option<ConnectionKey>,
    /// What is selected as it opens; everything when `None`.
    pub(in crate::app) selected: Option<std::ops::Range<usize>>,
    /// Shown under the field as it opens: why the value it reopens with was refused.
    pub(in crate::app) error: Option<String>,
    /// Shown under the field when the value is blank.
    pub(in crate::app) empty: SharedString,
}

impl TextPrompt {
    pub(in crate::app) fn new(
        title: impl Into<SharedString>,
        ok_text: impl Into<SharedString>,
        initial: String,
    ) -> Self {
        Self {
            title: title.into(),
            ok_text: ok_text.into(),
            initial,
            label: None,
            placeholder: None,
            prefix: None,
            trim: true,
            browse: None,
            selected: None,
            error: None,
            empty: t!("dialogs.enter_name").into(),
        }
    }
}

/// A dialog around a form: Cancel and `ok_text` under it, and `ok_text` or Enter runs
/// `submit`. A refusal keeps the dialog and what was typed, and lands in `error`, which
/// `content` shows under the field it is about.
pub(in crate::app) fn open_form_dialog<E: 'static>(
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
pub(in crate::app) fn directory_name_error(error: condr_core::DirectoryNameError) -> String {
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
pub(in crate::app) fn field_error(error: Option<String>, cx: &App) -> Option<Div> {
    error.map(|error| {
        div()
            .debug_selector(|| "field-error".into())
            .text_sm()
            .text_color(cx.theme().danger)
            .child(error)
    })
}

impl Condr {
    /// Shows a failure the user did not cause inside a dialog: a red toast on the main
    /// window that stays until dismissed, with a Copy button so the text can be pasted
    /// into an issue. The same failure again replaces its toast instead of stacking a
    /// new one. Deferred because the Window is unreachable during its own update.
    pub(super) fn report_error(&mut self, message: impl Into<String>, cx: &mut App) {
        struct ErrorToast;
        let message = message.into();
        self.last_error = Some(message.clone());
        let message: SharedString = message.into();
        // In the window last activated: where the person acted, or is looking (ADR 0043).
        let handle = self.active_view().handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let copied = message.clone();
                let note = Notification::error(message.clone())
                    .id1::<ErrorToast>(message.clone())
                    .action(move |_, _, _| {
                        let text = copied.clone();
                        Button::new("copy-error")
                            .label(t!("dialogs.copy"))
                            .small()
                            .ghost()
                            // As tall as a line of the message: Kit centres its icon on the
                            // first line and the message on the row, which a taller button
                            // would pull apart.
                            .h_5()
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                            })
                    });
                window.push_notification(note, cx);
            });
        });
    }

    pub(super) fn prompt_text(
        &mut self,
        title: impl Into<SharedString>,
        ok_text: impl Into<SharedString>,
        initial: String,
        apply: impl Fn(&mut Condr, String, &mut Window, &mut Context<Condr>) -> Result<(), String>
        + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_text_input(TextPrompt::new(title, ok_text, initial), apply, window, cx);
    }

    /// A path on `key`'s Device, typed or picked from the directories listed under the field.
    pub(super) fn prompt_server_path(
        &mut self,
        key: ConnectionKey,
        title: String,
        ok_text: impl Into<SharedString>,
        apply: impl Fn(&mut Condr, String, &mut Window, &mut Context<Condr>) -> Result<(), String>
        + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_text_input(
            TextPrompt {
                label: Some(t!("dialogs.root_directory").into()),
                placeholder: Some(t!("dialogs.absolute_path").into()),
                trim: false,
                browse: Some(key),
                empty: t!("dialogs.enter_path").into(),
                ..TextPrompt::new(title, ok_text, String::new())
            },
            apply,
            window,
            cx,
        );
    }

    pub(super) fn prompt_directory_on(
        &mut self,
        key: ConnectionKey,
        title: String,
        ok_text: impl Into<SharedString>,
        apply: impl Fn(&mut Condr, PathBuf, &mut Window, &mut Context<Condr>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ok_text: SharedString = ok_text.into();
        let Some(local_endpoint) = self
            .connection(key)
            .map(|connection| connection.endpoint.as_local_path().is_some())
        else {
            return;
        };
        if !local_endpoint {
            self.prompt_server_path(
                key,
                title,
                ok_text,
                move |this, path, window, cx| {
                    apply(this, PathBuf::from(path), window, cx);
                    Ok(())
                },
                window,
                cx,
            );
            return;
        }
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(title.clone().into()),
        });
        let owner = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                // `Ok(None)` is the user cancelling; an error means the native picker
                // never opened (on Linux: no xdg-desktop-portal), which the platform
                // explains in its message.
                let picked = match paths.await {
                    Ok(Ok(picked)) => Ok(picked),
                    Ok(Err(error)) => Err(error.to_string()),
                    Err(_) => Err(t!("dialogs.folder_picker_closed").into_owned()),
                };
                cx.update(|window, cx| {
                    owner.update(cx, |this, cx| match picked {
                        Ok(Some(paths)) => {
                            if let Some(path) = paths.into_iter().next() {
                                apply(this, path, window, cx);
                            }
                        }
                        Ok(None) => {}
                        Err(error) => {
                            // Say why, and take the path as text so work can go on.
                            this.report_error(error, cx);
                            this.prompt_server_path(
                                key,
                                title,
                                ok_text,
                                move |this, path, window, cx| {
                                    apply(this, PathBuf::from(path), window, cx);
                                    Ok(())
                                },
                                window,
                                cx,
                            );
                        }
                    })
                })
                .ok()?
                .ok()?;
                Some(())
            })
            .detach();
    }

    pub(super) fn prompt_text_input(
        &mut self,
        prompt: TextPrompt,
        apply: impl Fn(&mut Condr, String, &mut Window, &mut Context<Condr>) -> Result<(), String>
        + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let TextPrompt {
            title,
            ok_text,
            initial,
            label,
            placeholder,
            prefix,
            trim,
            browse,
            selected,
            error,
            empty,
        } = prompt;
        let input = cx.new(|cx| {
            let input = InputState::new(window, cx).default_value(initial);
            match placeholder {
                Some(placeholder) => input.placeholder(placeholder),
                None => input,
            }
        });
        if let Some(key) = browse {
            self.open_directory_browser(key, &input, cx);
        }
        let owner = cx.weak_entity();
        let error = cx.new(|_| error);
        let content = {
            let (input, owner, error) = (input.clone(), owner.clone(), error.clone());
            move |_: &mut Window, cx: &mut App| {
                let field = Input::new(&input)
                    .w_full()
                    .when_some(prefix, |field, prefix| {
                        field.prefix(div().text_color(cx.theme().muted_foreground).child(prefix))
                    });
                v_flex()
                    .gap_1()
                    .when_some(label.clone(), |column, label| {
                        column.child(div().text_sm().child(label))
                    })
                    .child(match browse {
                        Some(_) => browser_field(&owner, &input, field),
                        None => field.into_any_element(),
                    })
                    .children(browse.and_then(|_| render_directory_browser(&owner, &input, cx)))
                    .children(field_error(error.read(cx).clone(), cx))
                    .into_any_element()
            }
        };
        let submit = {
            let input = input.clone();
            move |window: &mut Window, cx: &mut App| {
                let value = input.read(cx).value().to_string();
                let Some(value) = accepted_text_input(value, trim) else {
                    return Err(empty.to_string());
                };
                let value = match prefix {
                    Some(prefix) => {
                        format!("{prefix}{}", value.strip_prefix(prefix).unwrap_or(&value))
                    }
                    None => value,
                };
                // Enter and Create take the highlighted row, as the field says.
                let value = match (browse, owner.upgrade()) {
                    (Some(_), Some(condr)) => condr.read(cx).browser_choice(&value),
                    _ => value,
                };
                owner
                    .update(cx, |this, cx| {
                        let result = apply(this, value, window, cx);
                        cx.notify();
                        result
                    })
                    .unwrap_or(Ok(()))
            }
        };
        window.defer(cx, move |window, cx| {
            open_form_dialog(title, ok_text, error, content, submit, window, cx);
            input.update(cx, |input, cx| {
                input.focus(window, cx);
                match selected {
                    Some(range) => input.set_selected_range(range, cx),
                    None => input.select_all(window, cx),
                }
            });
        });
    }

    pub(super) fn prompt_rename_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, session, workspace_id, _)) = self.presented() else {
            return;
        };
        let Some(workspace) = session.workspace(workspace_id) else {
            return;
        };
        self.prompt_rename_workspace_on(
            key,
            workspace.id(),
            workspace.name().to_owned(),
            window,
            cx,
        );
    }

    pub(super) fn prompt_rename_workspace_on(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_text(
            t!("dialogs.rename_workspace"),
            t!("dialogs.save"),
            name,
            move |this, name, _, _| {
                this.send_layout_to(key, LayoutCommand::RenameWorkspace { workspace_id, name });
                Ok(())
            },
            window,
            cx,
        );
    }

    pub(super) fn choose_worktree_directory_on(
        &mut self,
        key: ConnectionKey,
        parent_workspace_id: WorkspaceId,
        workspace_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_directory_on(
            key,
            t!("dialogs.open_worktree_from", workspace = workspace_name).into_owned(),
            t!("dialogs.open"),
            move |this, root_directory, window, cx| {
                this.send_presenting_layout_to(
                    key,
                    LayoutCommand::OpenWorktree {
                        parent_workspace_id,
                        root_directory,
                    },
                    window,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    pub(super) fn prompt_rename_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, session, _, tab_id)) = self.presented() else {
            return;
        };
        let Some(tab) = session.tab(tab_id) else {
            return;
        };
        self.prompt_rename_tab_on(key, tab.id(), tab.name().to_owned(), window, cx);
    }

    pub(super) fn prompt_rename_tab_on(
        &mut self,
        key: ConnectionKey,
        tab_id: TabId,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prompt_text(
            t!("dialogs.rename_tab"),
            t!("dialogs.save"),
            name,
            move |this, name, _, _| {
                this.send_layout_to(key, LayoutCommand::RenameTab { tab_id, name });
                Ok(())
            },
            window,
            cx,
        );
    }
}

pub(super) fn accepted_text_input(value: String, trim_value: bool) -> Option<String> {
    if value.trim().is_empty() {
        return None;
    }
    Some(if trim_value {
        value.trim().to_owned()
    } else {
        value
    })
}
