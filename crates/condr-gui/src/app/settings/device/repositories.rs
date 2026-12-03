//! Settings > Repositories (ADR 0086): what a repository's own files declare for its
//! worktrees, `.worktreeinclude` and `condr.toml`'s `[worktree]`, edited without writing
//! the files by hand, and its run configurations, in the editor the Run Configurations
//! dialog shows (ADR 0088). One group per repository that is the Root of an open Workspace
//! on the selected Device; saving writes the files and approves the commands.

use super::*;
use crate::app::run::{RunEditor, RunEditorEvent};
use condr_core::protocol::{RepositorySettings, RunEntry};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};

actions!(repository_settings, [SaveRepositories]);

/// What saving one edited repository sends: its worktree fields and its run
/// configurations with their renames, each only when edited.
type RepositorySave = (
    ConnectionKey,
    WorkspaceId,
    Option<[String; 3]>,
    Option<(Vec<condr_core::RunConfiguration>, Vec<(String, String)>)>,
);

/// The fields of one repository's group, kept while Settings is open.
pub(in crate::app) struct RepositoryForm {
    pub(in crate::app) include: Entity<TextareaState>,
    pub(in crate::app) setup: Entity<TextareaState>,
    pub(in crate::app) teardown: Entity<TextareaState>,
    pub(in crate::app) run: Entity<RunEditor>,
    /// What the fields were last filled from, which Revert restores and an edit differs
    /// from; `None` until the Server answered.
    base: Option<[String; 3]>,
    _changes: [Subscription; 4],
}

impl RepositoryForm {
    fn new(window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let field = |rows: usize,
                     placeholder: &str,
                     window: &mut Window,
                     cx: &mut Context<SettingsView>| {
            let placeholder = SharedString::from(placeholder.to_owned());
            let state = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(rows, 12)
                    .placeholder(placeholder)
            });
            let changes = cx.subscribe(&state, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            });
            (state, changes)
        };
        let (include, include_changes) = field(2, ".env\n.env.local", window, cx);
        let (setup, setup_changes) = field(2, "pnpm install", window, cx);
        let (teardown, teardown_changes) = field(1, "docker compose down", window, cx);
        let run = cx.new(|_| RunEditor::new());
        let run_changes = cx.subscribe(&run, |_, _, _: &RunEditorEvent, cx| cx.notify());
        Self {
            include,
            setup,
            teardown,
            run,
            base: None,
            _changes: [
                include_changes,
                setup_changes,
                teardown_changes,
                run_changes,
            ],
        }
    }

    /// Whether the worktree's fields differ from the files; the run configurations say
    /// their own.
    fn worktree_dirty(&self, cx: &App) -> bool {
        self.base
            .as_ref()
            .is_some_and(|base| *base != self.values(cx))
    }

    fn values(&self, cx: &App) -> [String; 3] {
        [&self.include, &self.setup, &self.teardown].map(|state| state.read(cx).value().to_string())
    }

    fn dirty(&self, cx: &App) -> bool {
        self.worktree_dirty(cx) || self.run.read(cx).dirty(cx)
    }

    fn fill(&mut self, values: [String; 3], window: &mut Window, cx: &mut Context<SettingsView>) {
        for (state, value) in [&self.include, &self.setup, &self.teardown]
            .into_iter()
            .zip(values.clone())
        {
            state.update(cx, |state, cx| state.set_value(value, window, cx));
        }
        self.base = Some(values);
    }

    /// Takes in a Server answer: the fields follow it unless the person has edited them,
    /// and Revert goes back to it either way.
    fn follow(
        &mut self,
        settings: &RepositorySettings,
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) {
        let configurations = settings.run.iter().map(RunEntry::configuration).collect();
        self.run
            .update(cx, |run, cx| run.follow(configurations, None, window, cx));
        let values = [
            settings.include.clone().unwrap_or_default(),
            settings.setup.clone().unwrap_or_default(),
            settings.teardown.clone().unwrap_or_default(),
        ];
        if self.base.as_ref() == Some(&values) {
            return;
        }
        if self.worktree_dirty(cx) {
            self.base = Some(values);
        } else {
            self.fill(values, window, cx);
        }
    }
}

struct RepositorySaved;

/// What a repository is called on its page and in what saving it says: its folder's name.
fn repository_name(repository: &std::path::Path) -> String {
    repository
        .file_name()
        .map_or_else(
            || repository.to_string_lossy(),
            |name| name.to_string_lossy(),
        )
        .into_owned()
}

/// The Workspaces on `key` whose Root is a repository's own, not a linked worktree's: the
/// ones Repositories asks about, first of each Root only.
pub(in crate::app) fn repository_workspaces(
    connection: &ServerConnection,
) -> Vec<(WorkspaceId, String)> {
    let Some(session) = connection.session() else {
        return Vec::new();
    };
    let mut roots = HashSet::new();
    session
        .workspaces()
        .iter()
        .filter(|workspace| {
            workspace.worktree().is_none()
                && connection
                    .model
                    .workspace_git
                    .get(&workspace.id())
                    .and_then(WorkspaceGitSnapshot::root_repository)
                    .is_some_and(|own| !own.linked_worktree)
                && roots.insert(workspace.root_directory().to_path_buf())
        })
        .map(|workspace| (workspace.id(), workspace.name().to_owned()))
        .collect()
}

/// A listed repository's Workspace, that Workspace's name, and the Server's last answer.
type ListedRepository = (
    WorkspaceId,
    String,
    Option<Result<RepositorySettings, String>>,
);

/// The repositories Repositories lists on a Device, each with what its Server last
/// answered: one per repository, the first Workspace of each, since two Workspaces in one
/// repository share its files.
fn listed_repositories(connection: &ServerConnection) -> Vec<ListedRepository> {
    let cached = &connection.resources.repository_settings;
    let mut shown = HashSet::new();
    repository_workspaces(connection)
        .into_iter()
        .map(|(id, name)| (id, name, cached.get(&id).cloned()))
        .filter(|(_, _, answer)| match answer {
            Some(Ok(settings)) => shown.insert(settings.repository.clone()),
            _ => true,
        })
        .collect()
}

impl Condr {
    /// Asks what Repository Settings shows for the repository `workspace_id` follows.
    pub(in crate::app) fn request_repository_settings(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        if let Some(request_id) = connection.send_request(|server_id, session_id, request_id| {
            ClientMessage::RepositorySettings {
                server_id,
                session_id,
                request_id,
                workspace_id,
            }
        }) {
            connection
                .resources
                .repository_settings
                .asked(workspace_id, request_id);
        }
    }

    /// Writes the fields into the repository `workspace_id` follows; the answer replaces
    /// what its group shows, and a failure is a toast (ADR 0020).
    fn save_repository_settings(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        [include, setup, teardown]: [String; 3],
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let filled = |text: String| (!text.trim().is_empty()).then_some(text);
        if let Some(request_id) = connection.send_request(|server_id, session_id, request_id| {
            ClientMessage::SaveRepositorySettings {
                server_id,
                session_id,
                request_id,
                workspace_id,
                setup: filled(setup),
                teardown: filled(teardown),
                include: filled(include),
            }
        }) {
            connection
                .resources
                .repository_saves
                .insert(request_id, workspace_id);
        }
    }

    /// Writes the run configurations Settings edited; the answer lands as a save does.
    fn save_run_configurations(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        configurations: Vec<condr_core::RunConfiguration>,
        renamed: Vec<(String, String)>,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        if let Some(request_id) = connection.send_request(|server_id, session_id, request_id| {
            ClientMessage::SaveRunConfigurations {
                server_id,
                session_id,
                request_id,
                workspace_id,
                configurations,
                renamed,
            }
        }) {
            connection
                .resources
                .repository_saves
                .insert(request_id, workspace_id);
        }
    }

    /// An answer about a repository's settings: a save from Run Configurations or from
    /// Settings, or what a page, dialog or Run widget asked for. A save in Settings says
    /// so there, where it was made.
    pub(in crate::app) fn land_repository_settings(
        &mut self,
        key: ConnectionKey,
        request_id: u64,
        workspace_id: WorkspaceId,
        result: Result<RepositorySettings, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .run_configurations
            .as_ref()
            .is_some_and(|dialog| dialog.waits_for(key, request_id))
        {
            self.land_run_configurations_save(result, cx);
            return true;
        }
        let settings_shown = self.settings.is_some();
        let main = self.main_window();
        let Some(connection) = self.connection_mut(key) else {
            return false;
        };
        let resources = &mut connection.resources;
        if resources.repository_saves.remove(&request_id).is_none() {
            return resources
                .repository_settings
                .land(workspace_id, request_id, result);
        }
        match result {
            Ok(settings) => {
                let name = repository_name(&settings.repository);
                let repository = settings.repository.clone();
                resources
                    .repository_settings
                    .replace(workspace_id, Ok(settings));
                self.ask_repository_again(key, workspace_id, &repository);
                if settings_shown {
                    let note =
                        Notification::success(t!("settings.repositories.saved", name = name))
                            .id1::<RepositorySaved>(name);
                    cx.defer(move |cx| {
                        let _ = main.update(cx, |_, window, cx| window.push_notification(note, cx));
                    });
                }
                self.finish_settings_leave(cx);
            }
            Err(error) => {
                // A refused save keeps Settings, and its edits, in view (ADR 0089).
                self.settings_leave = None;
                self.report_error(t!("settings.repositories.save_failed", error = error), cx);
            }
        }
        true
    }

    /// Sends `saves`; whether any went out, so an answer will come back.
    pub(in crate::app) fn send_repository_saves(&mut self, saves: Vec<RepositorySave>) -> bool {
        let before = self.repository_saves_waiting();
        for (key, workspace_id, values, run) in saves {
            if let Some(values) = values {
                self.save_repository_settings(key, workspace_id, values);
            }
            if let Some((configurations, renamed)) = run {
                self.save_run_configurations(key, workspace_id, configurations, renamed);
            }
        }
        self.repository_saves_waiting() > before
    }

    /// The repository saves still waiting for their answer, on every Device.
    pub(in crate::app) fn repository_saves_waiting(&self) -> usize {
        self.connections
            .iter()
            .map(|connection| connection.resources.repository_saves.len())
            .sum()
    }

    /// What a save wrote, the other Workspaces of the repository, its worktrees, read too:
    /// they ask again.
    pub(in crate::app) fn ask_repository_again(
        &mut self,
        key: ConnectionKey,
        saved: WorkspaceId,
        repository: &std::path::Path,
    ) {
        let Some(connection) = self.connection(key) else {
            return;
        };
        let cached = &connection.resources.repository_settings;
        let others: Vec<WorkspaceId> = cached
            .keys()
            .filter(|other| {
                **other != saved
                    && cached.get(other).is_some_and(|answer| {
                        answer
                            .as_ref()
                            .is_ok_and(|settings| settings.repository == repository)
                    })
            })
            .copied()
            .collect();
        for other in others {
            self.request_repository_settings(key, other);
        }
    }

    /// Opens Settings on the Repositories group of the repository `workspace_id` follows.
    pub(in crate::app) fn open_repository_settings(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let workspace_id = self
            .connection(key)
            .and_then(ServerConnection::session)
            .and_then(|session| session.workspace(workspace_id))
            .and_then(|workspace| workspace.worktree())
            .map_or(workspace_id, |worktree| worktree.parent_workspace_id());
        self.open_settings_at(
            Some(SettingsTarget::Repository(key, workspace_id)),
            window,
            cx,
        );
    }
}

impl SettingsView {
    /// The repositories whose fields differ from their files, on every Device: leaving
    /// Settings asks about them all (ADR 0089).
    pub(in crate::app) fn edited_repositories(
        &self,
        cx: &App,
    ) -> Vec<(ConnectionKey, WorkspaceId)> {
        self.repository_forms
            .iter()
            .filter(|(_, form)| form.dirty(cx))
            .map(|(id, _)| *id)
            .collect()
    }

    /// What saving `edited` sends.
    pub(in crate::app) fn repository_saves(
        &self,
        edited: &[(ConnectionKey, WorkspaceId)],
        cx: &App,
    ) -> Vec<RepositorySave> {
        edited
            .iter()
            .filter_map(|&(key, workspace_id)| {
                let form = self.repository_forms.get(&(key, workspace_id))?;
                let run = form.run.read(cx);
                Some((
                    key,
                    workspace_id,
                    form.worktree_dirty(cx).then(|| form.values(cx)),
                    run.dirty(cx).then(|| run.to_save(cx)),
                ))
            })
            .collect()
    }

    /// The selected Device's edited repositories, which its page's Revert and Save take.
    fn edited_here(&self, cx: &App) -> Vec<(ConnectionKey, WorkspaceId)> {
        let mut edited = self.edited_repositories(cx);
        edited.retain(|(key, _)| *key == self.selected_device);
        edited
    }

    /// Save, on the page or with Cmd/Ctrl+S: every edited repository of the selected
    /// Device goes to its Server, as IDEA's Apply takes every changed page.
    pub(in crate::app) fn save_repositories(&mut self, cx: &mut Context<Self>) {
        let saves = self.repository_saves(&self.edited_here(cx), cx);
        let _ = self
            .owner
            .update(cx, |owner, _| owner.send_repository_saves(saves));
        cx.notify();
    }

    /// The selected Device's repositories for the navigation, named as their groups are.
    pub(in crate::app) fn repository_entries(&self, cx: &App) -> Vec<(WorkspaceId, String)> {
        self.selected_connection(cx, |connection| {
            listed_repositories(connection)
                .into_iter()
                .map(|(id, name, answer)| match answer {
                    Some(Ok(settings)) => (id, repository_name(&settings.repository)),
                    _ => (id, name),
                })
                .collect()
        })
        .unwrap_or_default()
    }

    /// Revert: every edited repository's fields go back to its files.
    fn revert_repositories(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (key, workspace_id) in self.edited_here(cx) {
            if let Some(form) = self.repository_forms.get_mut(&(key, workspace_id)) {
                if let Some(base) = form.base.clone() {
                    form.fill(base, window, cx);
                }
                form.run.update(cx, |run, cx| run.revert(window, cx));
            }
        }
        cx.notify();
    }
}

/// The Repositories page for the selected Device, its forms made or refreshed as answers
/// arrive; `None` when it has no repository open. Each repository is a group, listed
/// under the page in the navigation, and Revert and Save sit in the page's header, taking
/// every edited repository at once, as IDEA's Settings do. With the index of the group
/// picked in the navigation, where the page scrolls.
pub(in crate::app) fn repositories_page(
    this: &mut SettingsView,
    settings: &Entity<SettingsView>,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Option<(SettingsPage, Option<usize>)> {
    let key = this.selected_device;
    let (listed, wanted, saving) = this.selected_connection(cx, |connection| {
        let resources = &connection.resources;
        let wanted: Vec<_> = repository_workspaces(connection)
            .into_iter()
            .filter(|(id, _)| resources.repository_settings.wants(id))
            .map(|(id, _)| id)
            .collect();
        let saving = !resources.repository_saves.is_empty();
        (listed_repositories(connection), wanted, saving)
    })?;
    if !wanted.is_empty() {
        let _ = this.owner.update(cx, |owner, _| {
            for workspace_id in wanted {
                owner.request_repository_settings(key, workspace_id);
            }
        });
    }
    if listed.is_empty() {
        return None;
    }
    let reveal = listed
        .iter()
        .position(|(id, _, _)| this.repository == Some(*id));
    let groups: Vec<_> = listed
        .into_iter()
        .map(|(workspace_id, name, answer)| {
            let form = this
                .repository_forms
                .entry((key, workspace_id))
                .or_insert_with(|| RepositoryForm::new(window, cx));
            if let Some(Ok(settings)) = &answer {
                form.follow(settings, window, cx);
            }
            repository_group(name, answer, form)
        })
        .collect();
    let edited = !this.edited_here(cx).is_empty();
    let (revert, save) = (settings.downgrade(), settings.downgrade());
    let actions = h_flex()
        .gap_2()
        .child(
            Button::new("repositories-revert")
                .label(t!("settings.repositories.revert"))
                .small()
                .outline()
                .disabled(!edited || saving)
                .on_click(move |_, window, cx| {
                    let _ = revert.update(cx, |this, cx| this.revert_repositories(window, cx));
                }),
        )
        .child(
            div().debug_selector(|| "repository-save".into()).child(
                Button::new("repositories-save")
                    .label(t!("settings.repositories.save"))
                    .small()
                    .primary()
                    .loading(saving)
                    .disabled(!edited || saving)
                    .on_click(move |_, _, cx| {
                        let _ = save.update(cx, |this, cx| this.save_repositories(cx));
                    }),
            ),
        );
    let page = SettingsPage::new(t!("settings.repositories.title"))
        .actions(actions)
        .groups(groups);
    Some((page, reveal))
}

/// One repository: its name over its path, then what each new worktree copies and runs,
/// and the commands it declares.
fn repository_group(
    name: String,
    answer: Option<Result<RepositorySettings, String>>,
    form: &RepositoryForm,
) -> SettingsGroup {
    let message = |text: SharedString, danger: bool| {
        lazy(move |_, cx| {
            div()
                .text_sm()
                .text_color(if danger {
                    cx.theme().danger
                } else {
                    cx.theme().muted_foreground
                })
                .child(text.clone())
        })
    };
    let settings = match answer {
        None => {
            return SettingsGroup::new()
                .title(name)
                .item(message(t!("settings.repositories.loading").into(), false));
        }
        Some(Err(error)) => {
            return SettingsGroup::new().title(name).item(message(
                t!("settings.repositories.read_failed", error = error).into(),
                true,
            ));
        }
        Some(Ok(settings)) => settings,
    };
    let text = |state: &Entity<TextareaState>, selector: &'static str| {
        let state = state.clone();
        move |_: &mut Window, cx: &mut App| {
            div()
                .w_full()
                .debug_selector(move || selector.into())
                .child(
                    Textarea::new(&state)
                        .small()
                        .text_sm()
                        .font_family(cx.theme().mono_font_family.clone()),
                )
        }
    };
    let field = |title: SharedString,
                 description: SharedString,
                 state: &Entity<TextareaState>,
                 selector: &'static str| {
        SettingRow::new(title, text(state, selector))
            .description(description.to_string())
            .vertical()
    };
    let mut group = SettingsGroup::new()
        .title(repository_name(&settings.repository))
        .description(settings.repository.to_string_lossy().into_owned())
        .item(field(
            t!("settings.repositories.include").into(),
            t!("settings.repositories.include_description").into(),
            &form.include,
            "repository-include",
        ))
        .item(field(
            t!("settings.repositories.setup").into(),
            t!("settings.repositories.setup_description").into(),
            &form.setup,
            "repository-setup",
        ))
        .item(field(
            t!("settings.repositories.teardown").into(),
            t!("settings.repositories.teardown_description").into(),
            &form.teardown,
            "repository-teardown",
        ));
    if settings.windows_overrides {
        group = group.item(message(
            t!("settings.repositories.windows_overrides").into(),
            false,
        ));
    }
    let run = form.run.clone();
    group.item(
        SettingRow::new(t!("settings.repositories.run"), move |_, _| {
            div()
                .w_full()
                .debug_selector(|| "repository-run".into())
                .child(run.clone())
        })
        .description(t!("settings.repositories.run_description").to_string())
        .vertical(),
    )
}
