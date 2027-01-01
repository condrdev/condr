//! The dialogs the root entity opens: a line of text, a path on a Device, a rename. How a
//! dialog is drawn is `widgets::dialogs`'.

use super::*;
use crate::widgets::dialogs::{field_error, open_form_dialog};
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
    /// Shown under the field when the value is blank; `None` takes a blank one.
    pub(in crate::app) empty: Option<SharedString>,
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
            empty: Some(t!("dialogs.enter_name").into()),
        }
    }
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
                empty: Some(t!("dialogs.enter_path").into()),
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
                let value = match (accepted_text_input(value, trim), &empty) {
                    (Some(value), _) => value,
                    (None, Some(empty)) => return Err(empty.to_string()),
                    (None, None) => String::new(),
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
                this.open_worktree_on(key, parent_workspace_id, root_directory, window, cx)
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
        let (tab_id, name) = (
            tab.id(),
            self.unnamed_tab_title(key, tab)
                .unwrap_or_else(|| tab.name().to_owned()),
        );
        self.prompt_rename_tab_on(key, tab_id, name, window, cx);
    }

    pub(super) fn prompt_rename_tab_on(
        &mut self,
        key: ConnectionKey,
        tab_id: TabId,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = name.clone();
        self.prompt_text(
            t!("dialogs.rename_tab"),
            t!("dialogs.save"),
            name,
            move |this, name, _, _| {
                // Saving the Pane title an unnamed Tab shows unchanged would stop it following it.
                if name != shown {
                    this.send_layout_to(key, LayoutCommand::RenameTab { tab_id, name });
                }
                Ok(())
            },
            window,
            cx,
        );
    }

    /// Names an Agent's Pane; a cleared field gives it back the title its placeholder shows
    /// (ADR 0118).
    pub(super) fn prompt_rename_agent_on(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(model) = self.connection(key).map(|connection| &connection.model) else {
            return;
        };
        let Some(agent) = model.agents().get(&pane_id) else {
            return;
        };
        let title = (model.terminal_titles().get(&pane_id).cloned()).unwrap_or_else(|| {
            let worker = Worker::in_pane(model, pane_id, agent.kind);
            worker.name().to_owned()
        });
        let shown = (model.pane_name(pane_id)).map_or_else(|| title.clone(), str::to_owned);
        self.prompt_text_input(
            TextPrompt {
                placeholder: Some(title.into()),
                empty: None,
                ..TextPrompt::new(
                    t!("dialogs.rename_agent"),
                    t!("dialogs.save"),
                    shown.clone(),
                )
            },
            move |this, name, _, _| {
                // Saving the title it shows unchanged would stop it following the Agent.
                if name != shown {
                    this.send_layout_to(key, LayoutCommand::RenamePane { pane_id, name });
                }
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
