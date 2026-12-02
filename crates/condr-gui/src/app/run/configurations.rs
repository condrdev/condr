//! Run Configurations (ADR 0088), as IntelliJ IDEA's dialog of that name: the list with
//! its toolbar on the left, the picked configuration's Name, Allow multiple instances and
//! Command on the right, and what stops a save at the bottom. The editor is one view,
//! shown by the dialog and by Settings > Repositories alike; each keeps its own.

use super::super::dialogs::field_error;
use super::*;
use condr_core::RunConfiguration;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Textarea, TextareaState};

/// One configuration as the editor holds it.
struct Draft {
    /// Its name in `condr.toml`, which a rename carries its Windows override from; `None`
    /// for one added here.
    saved_as: Option<String>,
    name: Entity<InputState>,
    command: Entity<TextareaState>,
    parallel: bool,
    _changes: [Subscription; 2],
}

pub(in crate::app) enum RunEditorEvent {
    Changed,
}

pub(in crate::app) struct RunEditor {
    drafts: Vec<Draft>,
    selected: Option<usize>,
    /// What the drafts were last filled from, which Revert restores and an edit differs
    /// from; `None` until the Server answered.
    base: Option<Vec<RunConfiguration>>,
}

impl EventEmitter<RunEditorEvent> for RunEditor {}

impl RunEditor {
    pub(in crate::app) fn new() -> Self {
        Self {
            drafts: Vec::new(),
            selected: None,
            base: None,
        }
    }

    fn draft(
        configuration: &RunConfiguration,
        saved_as: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Draft {
        let name = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(configuration.name.clone(), window, cx);
            state
        });
        let command = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx)
                .auto_grow(6, 16)
                .placeholder("pnpm dev");
            state.set_value(configuration.command.clone(), window, cx);
            state
        });
        let changed = |cx: &mut Context<Self>, event: &InputEvent| {
            if matches!(event, InputEvent::Change) {
                cx.emit(RunEditorEvent::Changed);
                cx.notify();
            }
        };
        Draft {
            saved_as,
            _changes: [
                cx.subscribe(&name, move |_, _, event, cx| changed(cx, event)),
                cx.subscribe(&command, move |_, _, event, cx| changed(cx, event)),
            ],
            name,
            command,
            parallel: configuration.parallel,
        }
    }

    /// The configurations as edited, in order.
    pub(in crate::app) fn configurations(&self, cx: &App) -> Vec<RunConfiguration> {
        self.drafts
            .iter()
            .map(|draft| RunConfiguration {
                name: draft.name.read(cx).value().to_string(),
                command: draft.command.read(cx).value().to_string(),
                parallel: draft.parallel,
            })
            .collect()
    }

    pub(in crate::app) fn is_loaded(&self) -> bool {
        self.base.is_some()
    }

    pub(in crate::app) fn dirty(&self, cx: &App) -> bool {
        self.base
            .as_ref()
            .is_some_and(|base| *base != self.configurations(cx))
    }

    /// What a save writes: the configurations with their names and commands trimmed, and
    /// the (old, new) names of the renamed ones.
    pub(in crate::app) fn to_save(
        &self,
        cx: &App,
    ) -> (Vec<RunConfiguration>, Vec<(String, String)>) {
        let configurations: Vec<RunConfiguration> = self
            .configurations(cx)
            .into_iter()
            .map(|configuration| RunConfiguration {
                name: configuration.name.trim().to_owned(),
                command: configuration.command.trim().to_owned(),
                parallel: configuration.parallel,
            })
            .collect();
        let renamed = self
            .drafts
            .iter()
            .zip(&configurations)
            .filter_map(|(draft, configuration)| {
                let old = draft.saved_as.as_ref()?;
                (*old != configuration.name).then(|| (old.clone(), configuration.name.clone()))
            })
            .collect();
        (configurations, renamed)
    }

    /// Why the configurations cannot be saved, IDEA's line at the bottom of the dialog.
    pub(in crate::app) fn error(&self, cx: &App) -> Option<String> {
        let (configurations, _) = self.to_save(cx);
        let mut names = HashSet::new();
        for configuration in &configurations {
            if configuration.name.is_empty() {
                return Some(t!("run.configurations.error.no_name").into_owned());
            }
            if !names.insert(configuration.name.as_str()) {
                return Some(
                    t!("run.configurations.error.twice", name = configuration.name).into_owned(),
                );
            }
            if configuration.command.is_empty() {
                return Some(
                    t!(
                        "run.configurations.error.no_command",
                        name = configuration.name
                    )
                    .into_owned(),
                );
            }
        }
        None
    }

    /// The picked configuration's name as it will be saved.
    pub(in crate::app) fn selected_name(&self, cx: &App) -> Option<String> {
        let draft = self.drafts.get(self.selected?)?;
        Some(draft.name.read(cx).value().trim().to_owned())
    }

    /// Fills the editor from `configurations`, keeping the picked one by name.
    fn fill(
        &mut self,
        configurations: Vec<RunConfiguration>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = self.selected_name(cx);
        self.drafts = configurations
            .iter()
            .map(|configuration| {
                Self::draft(configuration, Some(configuration.name.clone()), window, cx)
            })
            .collect();
        self.selected = picked
            .and_then(|name| {
                configurations
                    .iter()
                    .position(|configuration| configuration.name == name)
            })
            .or_else(|| (!self.drafts.is_empty()).then_some(0));
        self.base = Some(configurations);
        cx.emit(RunEditorEvent::Changed);
        cx.notify();
    }

    /// Takes in a Server answer: the editor follows it unless the person has edited it,
    /// and Revert goes back to it either way. `picked` names the one to show first.
    pub(in crate::app) fn follow(
        &mut self,
        configurations: Vec<RunConfiguration>,
        picked: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.base.as_ref() == Some(&configurations) {
            return;
        }
        if self.dirty(cx) {
            self.base = Some(configurations);
            cx.emit(RunEditorEvent::Changed);
            return;
        }
        let first = self.base.is_none();
        self.fill(configurations, window, cx);
        if first
            && let Some(index) = picked.and_then(|picked| {
                self.drafts
                    .iter()
                    .position(|draft| draft.saved_as.as_deref() == Some(picked))
            })
        {
            self.selected = Some(index);
        }
    }

    #[cfg(test)]
    pub(in crate::app) fn command_input(&self, index: usize) -> Entity<TextareaState> {
        self.drafts[index].command.clone()
    }

    pub(in crate::app) fn revert(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(base) = self.base.clone() {
            self.fill(base, window, cx);
        }
    }

    /// `name`, or `name (2)` and on when the list has it.
    fn unused_name(&self, name: &str, cx: &App) -> String {
        let taken: HashSet<String> = self
            .configurations(cx)
            .into_iter()
            .map(|configuration| configuration.name.trim().to_owned())
            .collect();
        std::iter::once(name.to_owned())
            .chain((2..).map(|instance| format!("{name} ({instance})")))
            .find(|candidate| !taken.contains(candidate))
            .expect("an unbounded sequence has a free name")
    }

    fn insert(
        &mut self,
        configuration: RunConfiguration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self
            .selected
            .map_or(self.drafts.len(), |selected| selected + 1);
        let draft = Self::draft(&configuration, None, window, cx);
        let focus = draft.name.clone();
        self.drafts.insert(index, draft);
        self.selected = Some(index);
        focus.update(cx, |name, cx| {
            name.focus(window, cx);
            name.select_all(window, cx);
        });
        cx.emit(RunEditorEvent::Changed);
        cx.notify();
    }

    /// +: a new configuration, IDEA's "Unnamed", after the picked one.
    pub(in crate::app) fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.unused_name(&t!("run.configurations.unnamed"), cx);
        self.insert(
            RunConfiguration {
                name,
                command: String::new(),
                parallel: false,
            },
            window,
            cx,
        );
    }

    fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut configuration) = self
            .selected
            .and_then(|selected| self.configurations(cx).into_iter().nth(selected))
        else {
            return;
        };
        configuration.name = self.unused_name(configuration.name.trim(), cx);
        self.insert(configuration, window, cx);
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self
            .selected
            .filter(|selected| *selected < self.drafts.len())
        else {
            return;
        };
        self.drafts.remove(selected);
        self.selected = (!self.drafts.is_empty()).then(|| selected.min(self.drafts.len() - 1));
        cx.emit(RunEditorEvent::Changed);
        cx.notify();
    }

    fn shift(&mut self, up: bool, cx: &mut Context<Self>) {
        let Some(selected) = self.selected else {
            return;
        };
        let Some(target) = (if up {
            selected.checked_sub(1)
        } else {
            Some(selected + 1).filter(|target| *target < self.drafts.len())
        }) else {
            return;
        };
        self.drafts.swap(selected, target);
        self.selected = Some(target);
        cx.emit(RunEditorEvent::Changed);
        cx.notify();
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected = Some(index);
        cx.notify();
    }
}

impl Render for RunEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        if self.base.is_none() {
            return div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t!("settings.repositories.loading"))
                .into_any_element();
        }
        let selected = self
            .selected
            .filter(|selected| *selected < self.drafts.len());
        let tool = |id: &'static str, glyph: Glyph, label: SharedString, enabled: bool| {
            Button::new(id)
                .debug_selector(move || id.into())
                .ghost()
                .xsmall()
                .icon(Icon::new(glyph))
                .tooltip(label.clone())
                .accessibility_label(label)
                .disabled(!enabled)
        };
        let toolbar = h_flex()
            .gap_0p5()
            .p_1()
            .border_b_1()
            .border_color(theme.border)
            .child(
                tool(
                    "run-configurations-add",
                    Glyph::Plus,
                    t!("run.configurations.add").into(),
                    true,
                )
                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
            )
            .child(
                tool(
                    "run-configurations-remove",
                    Glyph::Minus,
                    t!("run.configurations.remove").into(),
                    selected.is_some(),
                )
                .on_click(cx.listener(|this, _, _, cx| this.remove(cx))),
            )
            .child(
                tool(
                    "run-configurations-copy",
                    Glyph::Copy,
                    t!("run.configurations.copy").into(),
                    selected.is_some(),
                )
                .on_click(cx.listener(|this, _, window, cx| this.copy(window, cx))),
            )
            .child(
                tool(
                    "run-configurations-up",
                    Glyph::ArrowUp,
                    t!("run.configurations.up").into(),
                    selected.is_some_and(|selected| selected > 0),
                )
                .on_click(cx.listener(|this, _, _, cx| this.shift(true, cx))),
            )
            .child(
                tool(
                    "run-configurations-down",
                    Glyph::ArrowDown,
                    t!("run.configurations.down").into(),
                    selected.is_some_and(|selected| selected + 1 < self.drafts.len()),
                )
                .on_click(cx.listener(|this, _, _, cx| this.shift(false, cx))),
            );
        let rows = self.drafts.iter().enumerate().map(|(index, draft)| {
            let name = draft.name.read(cx).value().to_string();
            let chosen = Some(index) == selected;
            let selector = format!("run-configuration-{index}");
            div()
                .id(("run-configuration", index))
                .debug_selector(move || selector.clone())
                .h(rems(1.75))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .rounded(theme.radius)
                .text_sm()
                .cursor_pointer()
                .when(chosen, |row| row.bg(theme.list_active))
                .when(!chosen, |row| row.hover(|row| row.bg(theme.list_hover)))
                .child(
                    Icon::new(Glyph::SquareTerminal)
                        .xsmall()
                        .text_color(theme.muted_foreground),
                )
                .child(div().min_w_0().truncate().child(if name.trim().is_empty() {
                    t!("run.configurations.unnamed").into()
                } else {
                    SharedString::from(name)
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.select(index, cx)))
        });
        let list = v_flex()
            .id("run-configurations-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_1()
            .gap_0p5()
            .children(rows)
            .when(self.drafts.is_empty(), |list| {
                list.child(
                    v_flex()
                        .p_2()
                        .gap_1()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(t!("run.configurations.none"))
                        .child(
                            Button::new("run-configurations-add-first")
                                .debug_selector(|| "run-configurations-add-first".into())
                                .link()
                                .small()
                                .label(t!("run.configurations.add"))
                                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                        ),
                )
            });
        let label = |text: SharedString| div().w(rems(5.5)).flex_none().text_sm().child(text);
        let form = selected
            .and_then(|index| Some((index, self.drafts.get(index)?)))
            .map(|(index, draft)| {
                let parallel = draft.parallel;
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .p_3()
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_3()
                            .child(label(t!("run.configurations.name").into()))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .debug_selector(|| "run-configuration-name".into())
                                    .child(Input::new(&draft.name).small()),
                            )
                            .child(
                                Checkbox::new("run-configuration-parallel")
                                    .label(SharedString::from(
                                        t!("run.configurations.parallel").into_owned(),
                                    ))
                                    .checked(parallel)
                                    .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                        if let Some(draft) = this.drafts.get_mut(index) {
                                            draft.parallel = *checked;
                                        }
                                        cx.emit(RunEditorEvent::Changed);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_start()
                            .gap_3()
                            .child(label(t!("run.configurations.command").into()).pt_1())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .debug_selector(|| "run-configuration-command".into())
                                    .child(
                                        Textarea::new(&draft.command)
                                            .small()
                                            .text_sm()
                                            .font_family(theme.mono_font_family.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .pl(rems(6.25))
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(t!("run.configurations.command_description")),
                    )
            });
        v_flex()
            .debug_selector(|| "run-configurations".into())
            .w_full()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .h(rems(20.))
                    .items_stretch()
                    .border_1()
                    .border_color(theme.border)
                    .rounded(theme.radius)
                    .child(
                        v_flex()
                            .w(rems(13.))
                            .flex_none()
                            .border_r_1()
                            .border_color(theme.border)
                            .child(toolbar)
                            .child(list),
                    )
                    .children(form),
            )
            .children(field_error(self.error(cx), cx))
            .into_any_element()
    }
}

/// The open Run Configurations dialog (ADR 0088).
pub(in crate::app) struct RunConfigurationsDialog {
    key: ConnectionKey,
    workspace_id: WorkspaceId,
    window: AnyWindowHandle,
    pub(in crate::app) editor: Entity<RunEditor>,
    /// OK's save on its way, which closes the dialog once the Server wrote it.
    saving: Option<u64>,
    _changes: Subscription,
}

impl RunConfigurationsDialog {
    pub(in crate::app) fn waits_for(&self, key: ConnectionKey, request_id: u64) -> bool {
        self.key == key && self.saving == Some(request_id)
    }
}

impl Condr {
    /// Edit Configurations: the dialog over the run configurations of the repository the
    /// Workspace this window shows follows.
    pub(in crate::app) fn prompt_run_configurations(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((key, _, workspace_id, _)) = self.presented() else {
            return;
        };
        self.open_run_configurations(key, workspace_id, window, cx);
    }

    pub(in crate::app) fn open_run_configurations(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.run_menu = None;
        if self.connection(key).is_some_and(|connection| {
            !connection
                .resources
                .repository_settings
                .is_pending(&workspace_id)
        }) {
            self.request_repository_settings(key, workspace_id);
        }
        let editor = cx.new(|_| RunEditor::new());
        // Every edit reaches the footer, whose buttons the dialog's builder draws.
        let changes = cx.subscribe(&editor, |this, _, _: &RunEditorEvent, cx| {
            if let Some(handle) = this.run_configurations.as_ref().map(|dialog| dialog.window) {
                let _ = handle.update(cx, |_, window, _| window.refresh());
            }
        });
        self.run_configurations = Some(RunConfigurationsDialog {
            key,
            workspace_id,
            window: window.window_handle(),
            editor: editor.clone(),
            saving: None,
            _changes: changes,
        });
        self.follow_run_configurations(window, cx);
        let owner = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            window.open_dialog(cx, move |dialog, window, cx| {
                let _ = owner.update(cx, |this, cx| this.follow_run_configurations(window, cx));
                let state = editor.read(cx);
                let valid = state.is_loaded() && state.error(cx).is_none();
                let saving = owner.upgrade().is_some_and(|condr| {
                    condr
                        .read(cx)
                        .run_configurations
                        .as_ref()
                        .is_some_and(|dialog| dialog.saving.is_some())
                });
                let (ok_owner, close_owner, close_editor) =
                    (owner.clone(), owner.clone(), editor.clone());
                let content = editor.clone();
                dialog
                    .title(t!("run.configurations.title"))
                    .w(px(760.))
                    .content(move |body, _, _| body.child(content.clone()))
                    .footer(
                        DialogFooter::new()
                            .child(
                                Button::new("dialog-cancel")
                                    .debug_selector(|| "dialog-cancel".into())
                                    .label(t!("dialogs.cancel"))
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(Box::new(Cancel), cx)
                                    }),
                            )
                            .child(
                                Button::new("dialog-primary-action")
                                    .debug_selector(|| "dialog-primary-action".into())
                                    .primary()
                                    .label(t!("dialogs.ok"))
                                    .loading(saving)
                                    .disabled(!valid || saving)
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(
                                            Box::new(Confirm { secondary: false }),
                                            cx,
                                        )
                                    }),
                            ),
                    )
                    .on_ok(move |_, window, cx| {
                        ok_owner
                            .update(cx, |this, cx| this.finish_run_configurations(window, cx))
                            .unwrap_or(true)
                    })
                    .on_close(move |_, _, cx| {
                        let _ = close_owner.update(cx, |this, _| {
                            if this
                                .run_configurations
                                .as_ref()
                                .is_some_and(|open| open.editor == close_editor)
                            {
                                this.run_configurations = None;
                            }
                        });
                    })
            });
        });
    }

    /// The editor follows what the Server last said of the repository.
    fn follow_run_configurations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.run_configurations.as_ref() else {
            return;
        };
        let (key, workspace_id, editor) = (dialog.key, dialog.workspace_id, dialog.editor.clone());
        let Some(settings) = self.run_settings(key, workspace_id) else {
            return;
        };
        let configurations = settings.run.iter().map(RunEntry::configuration).collect();
        let picked = self
            .selected_run(key, settings)
            .map(|entry| entry.name.clone());
        editor.update(cx, |editor, cx| {
            editor.follow(configurations, picked.as_deref(), window, cx)
        });
    }

    /// OK: saves what was edited and closes once the Server wrote it, and leaves the
    /// picked configuration in the widget, as IDEA's does. Whether the dialog closes now.
    fn finish_run_configurations(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(dialog) = self.run_configurations.as_ref() else {
            return true;
        };
        let (key, workspace_id, editor) = (dialog.key, dialog.workspace_id, dialog.editor.clone());
        let state = editor.read(cx);
        if dialog.saving.is_some() || !state.is_loaded() || state.error(cx).is_some() {
            return false;
        }
        let picked = state.selected_name(cx);
        let save = state.dirty(cx).then(|| state.to_save(cx));
        if let (Some(name), Some(settings)) = (picked, self.run_settings(key, workspace_id)) {
            let repository = settings.repository.clone();
            self.select_run(key, repository, name, cx);
        }
        if let Some((configurations, renamed)) = save {
            let request_id = self.connection_mut(key).and_then(|connection| {
                connection.send_request(|server_id, session_id, request_id| {
                    ClientMessage::SaveRunConfigurations {
                        server_id,
                        session_id,
                        request_id,
                        workspace_id,
                        configurations,
                        renamed,
                    }
                })
            });
            if let (Some(request_id), Some(dialog)) = (request_id, self.run_configurations.as_mut())
            {
                dialog.saving = Some(request_id);
            }
            window.refresh();
            return false;
        }
        true
    }

    /// Closes the dialog; it is gone at once, though its exit still animates.
    fn close_run_configurations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_configurations = None;
        window.close_dialog(cx);
    }

    /// The Server's answer to OK's save: the settings as they now are, and the dialog
    /// closes; a failure is a toast and the dialog stays.
    pub(in crate::app) fn land_run_configurations_save(
        &mut self,
        result: Result<RepositorySettings, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.run_configurations.as_mut() else {
            return;
        };
        if dialog.saving.take().is_none() {
            return;
        }
        let (key, workspace_id, handle) = (dialog.key, dialog.workspace_id, dialog.window);
        let settings = match result {
            Ok(settings) => settings,
            Err(error) => {
                self.report_error(t!("run.configurations.save_failed", error = error), cx);
                let _ = handle.update(cx, |_, window, _| window.refresh());
                return;
            }
        };
        let repository = settings.repository.clone();
        if let Some(connection) = self.connection_mut(key) {
            connection
                .resources
                .repository_settings
                .replace(workspace_id, Ok(settings));
        }
        self.ask_repository_again(key, workspace_id, &repository);
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = owner.update(cx, |this, cx| this.close_run_configurations(window, cx));
                window.refresh();
            });
        });
    }
}
