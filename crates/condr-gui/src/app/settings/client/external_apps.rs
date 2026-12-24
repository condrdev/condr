//! The External apps page (ADR 0110): the editors "Open in" offers, and the commands that
//! show folders and files in the system's file manager's place.

use super::*;
use crate::app::open_in::{
    CustomEditor, FILE_MANAGER_ID, FileManager, OpenCommand, OpenTargetIcon, command_refusal,
};
use crate::widgets::dialogs::{field_error, open_form_dialog};
use rust_i18n::t;

/// What typing a command under Reveal files and leaving the field does; the screenshots call
/// it without the widget.
#[cfg(all(feature = "test-support", target_os = "macos"))]
pub(in crate::app) fn select_reveal_command(
    settings: &Entity<SettingsView>,
    command: SharedString,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| {
        this.reveal_files.draft = command;
        this.commit(TextFieldId::RevealFiles, cx);
    });
}

pub(in crate::app) fn external_apps_page(
    owner: &WeakEntity<Condr>,
    settings: &Entity<SettingsView>,
    cx: &App,
) -> SettingsPage {
    let command = |id, title| SettingRow::text_field(title, settings, id, Some("".into()), false);
    SettingsPage::new(t!("settings.external_apps.title"))
        .group(editors_group(owner, cx))
        .group(
            SettingsGroup::new()
                .title(message!("settings.external_apps.file_manager"))
                .item(command(
                    TextFieldId::OpenFolders,
                    message!("settings.external_apps.open_folders"),
                ))
                .item(command(
                    TextFieldId::RevealFiles,
                    message!("settings.external_apps.reveal_files"),
                )),
        )
}

/// The editors found on this machine, then the person's own with Edit and Remove. A list
/// that did not load says why and stays as it is in `config.toml`.
fn editors_group(owner: &WeakEntity<Condr>, cx: &App) -> SettingsGroup {
    let group = SettingsGroup::new().title(message!("settings.external_apps.editors"));
    let Some(condr) = owner.upgrade() else {
        return group;
    };
    let condr = condr.read(cx);
    let locked = condr.editors_error.is_some();
    let add_owner = owner.clone();
    let group = group.action(
        Button::new("add-editor")
            .debug_selector(|| "add-editor".into())
            .label(t!("settings.external_apps.add"))
            .outline()
            .disabled(locked)
            .on_click(move |_, window, cx| {
                let _ = add_owner.update(cx, |this, cx| this.prompt_editor(None, window, cx));
            }),
    );
    if let Some(error) = condr.editors_error.clone() {
        return group.item(lazy(move |_, cx| {
            div()
                .debug_selector(|| "editors-error".into())
                .text_sm()
                .text_color(cx.theme().danger)
                .child(error)
        }));
    }
    let detected = condr
        .open_targets
        .iter()
        .flatten()
        .filter(|target| matches!(target.command, OpenCommand::Program(..)))
        .map(|target| editor_row(target.icon, target.label(), None, detected_mark));
    let own = condr.custom_editors.iter().cloned().map(|editor| {
        let owner = owner.clone();
        let (name, command) = (editor.name.clone(), editor.command.clone());
        editor_row(
            OpenTargetIcon::Custom,
            name.into(),
            Some(command.into()),
            move |_| editor_actions(&owner, editor),
        )
    });
    let rows = detected.chain(own).collect::<Vec<_>>();
    if rows.is_empty() && condr.open_targets.is_some() {
        return group.item(lazy(|_, cx| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t!("settings.external_apps.no_editors"))
        }));
    }
    group.items(rows)
}

fn editor_row<E: IntoElement>(
    icon: OpenTargetIcon,
    name: SharedString,
    command: Option<SharedString>,
    control: impl FnOnce(&App) -> E + 'static,
) -> Lazy {
    lazy(move |_, cx| {
        h_flex()
            .w_full()
            .min_h(rems(2.))
            .gap_4()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(icon.icon().small().flex_none())
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(div().truncate().child(name))
                            .children(command.map(|command| {
                                div()
                                    .truncate()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(command)
                            })),
                    ),
            )
            .child(control(cx))
    })
}

fn detected_mark(cx: &App) -> Div {
    div()
        .flex_none()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(t!("settings.external_apps.detected"))
}

fn editor_actions(owner: &WeakEntity<Condr>, editor: CustomEditor) -> Div {
    let name = editor.name.trim().to_owned();
    let button = |action: &str, icon: Glyph, label: Cow<'static, str>| {
        let id = SharedString::from(format!("{action}-editor-{name}"));
        let selector = id.to_string();
        Button::new(id)
            .debug_selector(move || selector)
            .icon(Icon::new(icon))
            .ghost()
            .small()
            .tooltip(label.clone())
            .accessibility_label(label)
    };
    let (edit_owner, remove_owner) = (owner.clone(), owner.clone());
    let removed = name.clone();
    h_flex()
        .flex_none()
        .gap_1()
        .child(
            button(
                "edit",
                Glyph::Pencil,
                t!("settings.external_apps.edit", name = name),
            )
            .on_click(move |_, window, cx| {
                let editor = editor.clone();
                let _ =
                    edit_owner.update(cx, |this, cx| this.prompt_editor(Some(editor), window, cx));
            }),
        )
        .child(
            button(
                "remove",
                Glyph::Trash,
                t!("settings.external_apps.remove", name = name),
            )
            .on_click(move |_, _, cx| {
                let name = removed.clone();
                let _ = remove_owner.update(cx, |this, cx| this.remove_editor(name, cx));
            }),
        )
}

/// The field of the editor's form a refusal is about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EditorField {
    Name,
    Command,
}

impl Condr {
    /// Asks for a new editor's name and command, or for `editor`'s in place of what it has.
    pub(in crate::app) fn prompt_editor(
        &mut self,
        editor: Option<CustomEditor>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = editor.as_ref().map(|editor| editor.name.trim().to_owned());
        let (title, ok) = match &previous {
            Some(name) => (
                t!("settings.external_apps.edit", name = name),
                t!("settings.text_field.save"),
            ),
            None => (
                t!("settings.external_apps.add_editor"),
                t!("settings.external_apps.add"),
            ),
        };
        let (name, command) = editor
            .map(|editor| (editor.name, editor.command))
            .unwrap_or_default();
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name));
        let command = cx.new(|cx| InputState::new(window, cx).default_value(command));
        let error = cx.new(|_| None::<(EditorField, String)>);
        let content = {
            let fields = [
                (
                    EditorField::Name,
                    SharedString::from(t!("settings.external_apps.name")),
                    name.clone(),
                ),
                (
                    EditorField::Command,
                    SharedString::from(t!("settings.external_apps.command")),
                    command.clone(),
                ),
            ];
            let error = error.clone();
            move |_: &mut Window, cx: &mut App| {
                let error = error.read(cx).clone();
                v_flex()
                    .gap_2()
                    .children(fields.iter().map(|(at, label, input)| {
                        let selector = match at {
                            EditorField::Name => "editor-name",
                            EditorField::Command => "editor-command",
                        };
                        let refused = error
                            .clone()
                            .filter(|(field, _)| field == at)
                            .map(|(_, message)| message);
                        v_flex()
                            .gap_1()
                            .child(div().text_sm().child(label.clone()))
                            .child(
                                div()
                                    .debug_selector(move || selector.into())
                                    .child(Input::new(input).w_full()),
                            )
                            .children(field_error(refused, cx))
                    }))
                    .into_any_element()
            }
        };
        let owner = cx.weak_entity();
        let first = name.clone();
        let submit = move |_: &mut Window, cx: &mut App| {
            let [name, command] =
                [&name, &command].map(|input| input.read(cx).value().trim().to_owned());
            let editor = CustomEditor { name, command };
            owner
                .update(cx, |this, cx| {
                    this.check_editor(previous.as_deref(), &editor)?;
                    this.put_editor(previous.clone(), editor, cx);
                    Ok(())
                })
                .unwrap_or(Ok(()))
        };
        window.defer(cx, move |window, cx| {
            open_form_dialog(title.into(), ok.into(), error, content, submit, window, cx);
            first.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        });
    }

    fn check_editor(
        &self,
        previous: Option<&str>,
        editor: &CustomEditor,
    ) -> Result<(), (EditorField, String)> {
        let name = editor.name.as_str();
        let refuse = |field, why: Cow<'static, str>| Err((field, why.into_owned()));
        if name.is_empty() {
            return refuse(EditorField::Name, t!("dialogs.enter_name"));
        }
        // The key a project's choice is saved under, which the file manager has one of too.
        let taken = self
            .custom_editors
            .iter()
            .map(|editor| editor.name.trim())
            .chain([FILE_MANAGER_ID])
            .any(|other| other == name && Some(other) != previous);
        if taken {
            return refuse(
                EditorField::Name,
                t!("settings.external_apps.name_taken", name = name),
            );
        }
        if editor.command.is_empty() {
            return refuse(
                EditorField::Command,
                t!("settings.external_apps.enter_command"),
            );
        }
        match command_refusal(&editor.command) {
            Some(why) => Err((EditorField::Command, why)),
            None => Ok(()),
        }
    }
}

impl SettingsView {
    /// Takes one of the file manager's commands, or empty for the system's own.
    pub(in crate::app::settings) fn commit_file_manager(
        &mut self,
        id: TextFieldId,
        cx: &mut Context<Self>,
    ) -> CommitOutcome {
        let command = self.field(id).draft.trim().to_owned();
        let refused = Some(command.as_str())
            .filter(|command| !command.is_empty())
            .and_then(command_refusal)
            .map(SharedString::from);
        let opens = id == TextFieldId::OpenFolders;
        *(if opens {
            &mut self.open_folders_refused
        } else {
            &mut self.reveal_files_refused
        }) = refused.clone();
        if refused.is_some() {
            return CommitOutcome::Invalid;
        }
        let set = self.owner.update(cx, |owner, cx| {
            let files = owner.file_manager.clone();
            let files = if opens {
                FileManager {
                    open: command,
                    ..files
                }
            } else {
                FileManager {
                    reveal: command,
                    ..files
                }
            };
            owner.set_file_manager(files, cx);
        });
        CommitOutcome::from_queued(set.is_ok())
    }
}
