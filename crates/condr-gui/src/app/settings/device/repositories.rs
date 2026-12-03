//! Settings > Repositories (ADR 0086): what a repository's own files declare for its
//! worktrees, `.worktreeinclude` and `condr.toml`'s `[worktree]`, edited without writing
//! the files by hand, and its run configurations, in the editor the Run Configurations
//! dialog shows (ADR 0088). The page lists the repositories that are the Root of an open
//! Workspace on the selected Device, and each opens an editor of its own, with Save and
//! Cancel under it (ADR 0086); saving writes the files and approves the commands.

use super::*;
use crate::app::left_sidebar::CondrSidebarIcon;
use crate::app::run::{RunEditor, RunEditorEvent};
use condr_core::protocol::{RepositorySettings, RunEntry};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::list::ListItem;

actions!(repository_settings, [SaveRepositories]);

/// What saving one edited repository sends: its worktree fields and its run
/// configurations with their renames, each only when edited.
type RepositorySave = (
    ConnectionKey,
    WorkspaceId,
    Option<[String; 3]>,
    Option<(Vec<condr_core::RunConfiguration>, Vec<(String, String)>)>,
);

/// The fields of the repository being edited, kept while its editor shows.
pub(in crate::app) struct RepositoryForm {
    pub(in crate::app) include: Entity<TextareaState>,
    pub(in crate::app) setup: Entity<TextareaState>,
    pub(in crate::app) teardown: Entity<TextareaState>,
    pub(in crate::app) run: Entity<RunEditor>,
    /// What the fields were last filled from, which an edit differs from; `None` until the
    /// Server answered.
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

    /// Takes in a Server answer: the fields follow it unless the person has edited them.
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
/// ones Repositories asks about, first of each Root only, with their names and Roots.
fn repository_workspaces(connection: &ServerConnection) -> Vec<(WorkspaceId, String, PathBuf)> {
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
        .map(|workspace| {
            (
                workspace.id(),
                workspace.name().to_owned(),
                workspace.root_directory().to_path_buf(),
            )
        })
        .collect()
}

/// A listed repository's Workspace, that Workspace's name and Root, and the Server's last
/// answer.
type ListedRepository = (
    WorkspaceId,
    String,
    PathBuf,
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
        .map(|(id, name, root)| (id, name, root, cached.get(&id).cloned()))
        .filter(|(_, _, _, answer)| match answer {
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
    /// what its editor shows, and a failure is a toast (ADR 0020).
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

    /// Sends `save`; whether any of it went out, so an answer will come back.
    pub(in crate::app) fn send_repository_save(
        &mut self,
        (key, workspace_id, values, run): RepositorySave,
    ) -> bool {
        let before = self.repository_saves_waiting();
        if let Some(values) = values {
            self.save_repository_settings(key, workspace_id, values);
        }
        if let Some((configurations, renamed)) = run {
            self.save_run_configurations(key, workspace_id, configurations, renamed);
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

    /// Opens Settings on the editor of the repository `workspace_id` follows.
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
    /// Whether the repository being edited differs from its files: leaving its editor asks
    /// first (ADR 0086).
    pub(in crate::app) fn repository_edited(&self, cx: &App) -> bool {
        self.repository_form
            .as_ref()
            .is_some_and(|form| form.dirty(cx))
    }

    /// What saving the repository being edited sends.
    pub(in crate::app) fn repository_save(&self, cx: &App) -> Option<RepositorySave> {
        let workspace_id = self.repository?;
        let form = self.repository_form.as_ref()?;
        let run = form.run.read(cx);
        Some((
            self.selected_device,
            workspace_id,
            form.worktree_dirty(cx).then(|| form.values(cx)),
            run.dirty(cx).then(|| run.to_save(cx)),
        ))
    }

    /// Save, under the editor or with Cmd/Ctrl+S; the editor stays (ADR 0086).
    pub(in crate::app) fn save_repository(&mut self, cx: &mut Context<Self>) {
        if !self.repository_edited(cx) {
            return;
        }
        if let Some(save) = self.repository_save(cx) {
            let _ = self
                .owner
                .update(cx, |owner, _| owner.send_repository_save(save));
        }
        cx.notify();
    }
}

/// Repositories for the selected Device: the list of its repositories, or the editor of
/// the one picked, its form made or refreshed as answers arrive (ADR 0086).
pub(in crate::app) fn repositories_page(
    this: &mut SettingsView,
    settings: &Entity<SettingsView>,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Option<SettingsPage> {
    let key = this.selected_device;
    let (workspaces, listed, wanted, saving) = this.selected_connection(cx, |connection| {
        let resources = &connection.resources;
        let workspaces = repository_workspaces(connection);
        let wanted: Vec<_> = workspaces
            .iter()
            .filter(|(id, _, _)| resources.repository_settings.wants(id))
            .map(|(id, _, _)| *id)
            .collect();
        let saving = !resources.repository_saves.is_empty();
        (workspaces, listed_repositories(connection), wanted, saving)
    })?;
    if !wanted.is_empty() {
        let _ = this.owner.update(cx, |owner, _| {
            for workspace_id in wanted {
                owner.request_repository_settings(key, workspace_id);
            }
        });
    }
    let edited = this.repository.and_then(|id| {
        let (_, name, _) = workspaces.into_iter().find(|(other, _, _)| *other == id)?;
        let answer = this.selected_connection(cx, |connection| {
            connection.resources.repository_settings.get(&id).cloned()
        })?;
        Some((name, answer))
    });
    match edited {
        Some((name, answer)) => Some(repository_page(
            this, settings, name, answer, saving, window, cx,
        )),
        None => {
            // Its Workspace closed: back to the list.
            this.repository = None;
            this.repository_form = None;
            Some(list_page(settings, key, listed))
        }
    }
}

/// The list: each repository's avatar, as the sidebar draws its Workspace, its name over
/// its path, and a chevron into its editor.
fn list_page(
    settings: &Entity<SettingsView>,
    key: ConnectionKey,
    listed: Vec<ListedRepository>,
) -> SettingsPage {
    let page = SettingsPage::new(t!("settings.repositories.title"));
    if listed.is_empty() {
        return page.group(SettingsGroup::new().item(lazy(|_, cx| {
            div()
                .debug_selector(|| "repositories-empty".into())
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t!("settings.repositories.empty"))
        })));
    }
    let count = listed.len();
    let rows = listed
        .into_iter()
        .enumerate()
        .map(|(index, (workspace_id, name, root, answer))| {
            let settings = settings.downgrade();
            let (name, path) = match &answer {
                Some(Ok(answered)) => (
                    repository_name(&answered.repository),
                    answered.repository.to_string_lossy().into_owned(),
                ),
                _ => (name, root.to_string_lossy().into_owned()),
            };
            lazy(move |_, cx| {
                let theme = cx.theme();
                let (muted, border, radius) = (theme.muted_foreground, theme.border, theme.radius);
                let selector = format!("settings-repository-{}", workspace_id.as_u64());
                let avatar = CondrSidebarIcon::avatar(
                    &name,
                    &root.to_string_lossy(),
                    format!("{selector}-avatar"),
                )
                .render(cx);
                ListItem::new(SharedString::from(selector.clone()))
                    .debug_selector(move || selector.clone())
                    .px_4()
                    .py_2()
                    .when(index == 0, |row| row.rounded_t(radius))
                    .when(index + 1 == count, |row| row.rounded_b(radius))
                    .when(index + 1 < count, |row| {
                        row.border_b_1().border_color(border)
                    })
                    .child(
                        h_flex().gap_3().items_center().child(avatar).child(
                            v_flex()
                                .min_w_0()
                                .child(div().truncate().child(name.clone()))
                                .child(
                                    div()
                                        .truncate()
                                        .text_sm()
                                        .text_color(muted)
                                        .child(path.clone()),
                                ),
                        ),
                    )
                    .suffix(move |_, _| Icon::new(IconName::ChevronRight).small().text_color(muted))
                    .on_click(move |_, window, cx| {
                        let _ = settings.update(cx, |this, cx| {
                            this.navigate(SettingsTarget::Repository(key, workspace_id), window, cx)
                        });
                    })
            })
        });
    page.group(SettingsGroup::new().flush().items(rows))
}

/// One repository's editor: what each new worktree copies and runs and the commands it
/// declares, under Repositories / its name, with Cancel and Save below.
fn repository_page(
    this: &mut SettingsView,
    settings: &Entity<SettingsView>,
    name: String,
    answer: Option<Result<RepositorySettings, String>>,
    saving: bool,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> SettingsPage {
    let form = this
        .repository_form
        .get_or_insert_with(|| RepositoryForm::new(window, cx));
    if let Some(Ok(answered)) = &answer {
        form.follow(answered, window, cx);
    }
    let edited = form.dirty(cx);
    let (title, path) = match &answer {
        Some(Ok(answered)) => (
            repository_name(&answered.repository),
            Some(answered.repository.to_string_lossy().into_owned()),
        ),
        _ => (name, None),
    };
    let group = repository_group(answer, form);
    let (list, cancel, save) = (
        settings.downgrade(),
        settings.downgrade(),
        settings.downgrade(),
    );
    let footer = h_flex()
        .gap_2()
        .child(
            Button::new("repository-cancel")
                .debug_selector(|| "repository-cancel".into())
                .label(t!("settings.repositories.cancel"))
                .small()
                .outline()
                .on_click(move |_, _, cx| {
                    // Cancel drops the edits without asking.
                    let _ = cancel.update(cx, |this, cx| {
                        this.go_to(SettingsTarget::Page(SettingsPageId::Repositories), cx)
                    });
                }),
        )
        .child(
            div().debug_selector(|| "repository-save".into()).child(
                Button::new("repository-save")
                    .label(t!("settings.repositories.save"))
                    .small()
                    .primary()
                    .loading(saving)
                    .disabled(!edited || saving)
                    .on_click(move |_, _, cx| {
                        let _ = save.update(cx, |this, cx| this.save_repository(cx));
                    }),
            ),
        );
    let mut page = SettingsPage::new(title)
        .parent(t!("settings.repositories.title"), move |window, cx| {
            let _ = list.update(cx, |this, cx| {
                this.navigate(
                    SettingsTarget::Page(SettingsPageId::Repositories),
                    window,
                    cx,
                )
            });
        })
        .group(group)
        .footer(footer);
    if let Some(path) = path {
        page = page.description(path);
    }
    page
}

/// The editor's fields: what each new worktree copies and runs, and the commands the
/// repository declares.
fn repository_group(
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
                .item(message(t!("settings.repositories.loading").into(), false));
        }
        Some(Err(error)) => {
            return SettingsGroup::new().item(message(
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
