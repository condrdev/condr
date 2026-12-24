use super::*;
use condr_core::protocol::{AdminRequest, Failure, SetServerSettings, kind};
use rust_i18n::t;

/// How long "Saved" stays beside a field after its value went out.
const SAVED_HINT: Duration = Duration::from_secs(2);

/// A free-text setting. Typing only moves `draft`; leaving the field, pressing Enter or
/// the Save button shown while the draft is unsent commits it. So a half-typed value
/// never reaches the config file or a Server, and the field is never rewritten under
/// the user. `committed` is the last accepted draft (including a staged Listen address),
/// not the normalized value that came back.
pub(in crate::app) struct TextField {
    pub(in crate::app) input: Entity<InputState>,
    pub(super) draft: SharedString,
    pub(super) committed: SharedString,
    /// The Server's value when the field last took one: a different one, from the first
    /// `Status` after Settings opened or from another window, replaces an unedited field.
    pub(super) seen: SharedString,
}

impl TextField {
    pub(super) fn dirty(&self) -> bool {
        self.draft != self.committed
    }

    /// Picking another Server replaces the value under the field.
    pub(super) fn reset(&mut self, value: SharedString) {
        self.draft = value.clone();
        self.committed = value.clone();
        self.seen = value;
    }

    /// Takes the Server's `value` if it changed since the field last saw it and nothing
    /// typed waits in the field, or it is what was typed; a staged or half-typed draft
    /// stays.
    pub(super) fn follow(&mut self, value: SharedString) {
        if value == self.seen {
            return;
        }
        if !self.dirty() || self.draft.trim() == value.as_ref() {
            self.draft = value.clone();
            self.committed = value.clone();
        }
        self.seen = value;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::app) enum TextFieldId {
    Shell,
    Listen,
    ProxyUrl,
    OpenFolders,
    RevealFiles,
}

impl TextFieldId {
    /// Its reset button's id, `setting-reset-{id}` to tests.
    fn reset_id(self) -> &'static str {
        match self {
            Self::Shell => "shell",
            Self::Listen => "listen",
            Self::ProxyUrl => "proxy-url",
            Self::OpenFolders => "open-folders",
            Self::RevealFiles => "reveal-files",
        }
    }
}

/// A commit may validate a local draft without sending it, or fail before it queues.
pub(super) enum CommitOutcome {
    Invalid,
    Unavailable,
    Staged,
    Queued,
    /// The Server's answer says whether it is saved, see [`SettingsView::shell_answered`].
    Asked,
}

impl CommitOutcome {
    pub(super) fn from_queued(queued: bool) -> Self {
        if queued {
            Self::Queued
        } else {
            Self::Unavailable
        }
    }
}

impl SettingsView {
    pub(super) fn text_field(
        id: TextFieldId,
        initial: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TextField {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(initial.clone()));
        cx.subscribe(
            &input,
            move |this, input, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    this.field_mut(id).draft = input.read(cx).value();
                    cx.notify();
                }
                InputEvent::Blur | InputEvent::PressEnter { .. } => this.commit(id, cx),
                InputEvent::Focus => {}
            },
        )
        .detach();
        TextField {
            input,
            draft: initial.clone(),
            committed: initial.clone(),
            seen: initial,
        }
    }

    pub(super) fn field(&self, id: TextFieldId) -> &TextField {
        match id {
            TextFieldId::Shell => &self.shell,
            TextFieldId::Listen => &self.listen,
            TextFieldId::ProxyUrl => &self.proxy_url,
            TextFieldId::OpenFolders => &self.open_folders,
            TextFieldId::RevealFiles => &self.reveal_files,
        }
    }

    pub(super) fn field_mut(&mut self, id: TextFieldId) -> &mut TextField {
        match id {
            TextFieldId::Shell => &mut self.shell,
            TextFieldId::Listen => &mut self.listen,
            TextFieldId::ProxyUrl => &mut self.proxy_url,
            TextFieldId::OpenFolders => &mut self.open_folders,
            TextFieldId::RevealFiles => &mut self.reveal_files,
        }
    }

    /// Why the draft was refused, beside the field until it is fixed.
    pub(super) fn refusal(&self, id: TextFieldId) -> Option<SharedString> {
        match id {
            TextFieldId::Listen if self.listen_refused => {
                Some(t!("settings.text_field.enter_host_port").into())
            }
            TextFieldId::ProxyUrl => self.proxy_url_refused.clone(),
            TextFieldId::Shell => self.shell_refused.clone(),
            TextFieldId::OpenFolders => self.open_folders_refused.clone(),
            TextFieldId::RevealFiles => self.reveal_files_refused.clone(),
            _ => None,
        }
    }

    /// Only an accepted draft becomes committed. A disabled listener stages its address
    /// locally; an unavailable Server leaves the draft dirty so it can be retried.
    pub(super) fn commit(&mut self, id: TextFieldId, cx: &mut Context<Self>) {
        let draft = self.field(id).draft.clone();
        let outcome = match id {
            TextFieldId::Shell => {
                self.shell_refused = None;
                let key = self.selected_device;
                let request = AdminRequest::SetServerSetting(SetServerSettings {
                    setting: ServerSetting::Shell(draft.to_string()),
                });
                let sent = self
                    .owner
                    .update(cx, |owner, _| owner.server_admin(key, request))
                    .unwrap_or(false);
                if sent {
                    CommitOutcome::Asked
                } else {
                    CommitOutcome::Unavailable
                }
            }
            TextFieldId::Listen => self.commit_listen(cx),
            TextFieldId::ProxyUrl => self.commit_proxy_url(cx),
            TextFieldId::OpenFolders | TextFieldId::RevealFiles => self.commit_file_manager(id, cx),
        };
        self.saved = None;
        self._saved_clear = None;
        match outcome {
            CommitOutcome::Invalid | CommitOutcome::Unavailable | CommitOutcome::Asked => {}
            CommitOutcome::Staged => self.field_mut(id).committed = draft,
            CommitOutcome::Queued => {
                self.field_mut(id).committed = draft;
                self.show_saved(id, cx);
            }
        }
        cx.notify();
    }

    fn show_saved(&mut self, id: TextFieldId, cx: &mut Context<Self>) {
        self.saved = Some(id);
        self._saved_clear = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVED_HINT).await;
            let _ = this.update(cx, |this, cx| {
                if this.saved == Some(id) {
                    this.saved = None;
                    cx.notify();
                }
            });
        }));
    }

    /// The Server of `key` answered `shell` (ADR 0109). Says whether the field took it: it
    /// still shows that Device's `shell`, and a refusal is about what was typed.
    pub(super) fn shell_answered(
        &mut self,
        key: ConnectionKey,
        shell: &str,
        outcome: &Result<(), Failure>,
        cx: &mut Context<Self>,
    ) -> bool {
        let shell = shell.trim();
        if key != self.selected_device || self.shell.draft.trim() != shell {
            return false;
        }
        match outcome {
            Ok(()) => {
                self.shell.draft = shell.to_owned().into();
                self.shell.committed = self.shell.draft.clone();
                self.show_saved(TextFieldId::Shell, cx);
            }
            Err(failure) if failure.is(kind::UNCLOSED_QUOTE) => {
                self.shell_refused = Some(t!("settings.text_field.unclosed_quote").into());
            }
            Err(failure) if let Some(program) = failure.details.get("program") => {
                self.shell_refused =
                    Some(t!("settings.text_field.program_not_found", program = program).into());
            }
            Err(_) => return false,
        }
        cx.notify();
        true
    }
}

impl SettingRow {
    /// A free-text setting: the field with, to its left, Save while the draft is unsent
    /// and "Saved" for a moment after; the input itself stays put. With a `default`, a
    /// reset button while the committed value differs. Only a field for how other devices
    /// reach a Device is ever `locked`, so a locked one says why on hover.
    pub(super) fn text_field(
        title: impl Into<Message>,
        settings: &Entity<SettingsView>,
        id: TextFieldId,
        default: Option<SharedString>,
        locked: bool,
    ) -> Self {
        let render = settings.clone();
        let row = Self::new(title, move |window, cx| {
            let (input, draft, unsent, saved, refusal) = {
                let this = render.read(cx);
                let field = this.field(id);
                (
                    field.input.clone(),
                    field.draft.clone(),
                    field.dirty(),
                    this.saved == Some(id),
                    this.refusal(id),
                )
            };
            if input.read(cx).value() != draft {
                input.update(cx, |input, cx| input.set_value(draft, window, cx));
            }
            let settings = render.clone();
            h_flex()
                .gap_2()
                .items_center()
                .when_some(refusal, |row, refusal| {
                    // One naming a long path wraps instead of pushing the field out.
                    row.child(
                        div()
                            .debug_selector(move || format!("settings-refused-{id:?}"))
                            .max_w_48()
                            .text_sm()
                            .text_right()
                            .text_color(cx.theme().danger)
                            .child(refusal),
                    )
                })
                .when(unsent, |row| {
                    row.child(
                        Button::new(format!("save-{id:?}"))
                            .debug_selector(move || format!("settings-save-{id:?}"))
                            .label(t!("settings.text_field.save"))
                            .outline()
                            .on_click(move |_, _, cx| {
                                settings.update(cx, |this, cx| this.commit(id, cx));
                            }),
                    )
                })
                .when(saved && !unsent, |row| {
                    row.child(
                        div()
                            .debug_selector(move || format!("settings-saved-{id:?}"))
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(t!("settings.text_field.saved")),
                    )
                })
                .child(
                    div()
                        .id(SharedString::from(format!("text-field-{id:?}")))
                        .debug_selector(move || format!("text-field-{id:?}"))
                        .when(locked, |field| {
                            field.tooltip(|window, cx| {
                                Tooltip::new(reachability_locked()).build(window, cx)
                            })
                        })
                        .child(Input::new(&input).w_64().disabled(locked)),
                )
        })
        .disabled(locked);
        let Some(default) = default else {
            return row;
        };
        let (dirty, reset) = (settings.clone(), settings.clone());
        let reset_to = default.clone();
        row.reset(
            id.reset_id(),
            move |cx| dirty.read(cx).field(id).committed != default,
            move |_, cx| {
                let default = reset_to.clone();
                reset.update(cx, |this, cx| {
                    this.field_mut(id).draft = default;
                    this.commit(id, cx);
                });
            },
        )
    }
}
