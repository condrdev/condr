//! New Worktree (ADR 0087), as IntelliJ IDEA's dialog: the branch it starts from, whether
//! that is a new branch, the folder's name and where it goes, and what of the repository's
//! own setup comes along. Create Worktree, Git Graph's branch menu and a Task's Start in a
//! new worktree fill in the same form; one is open at a time.

use super::*;
use crate::widgets::dialogs::field_error;
use condr_core::GitBranches;
use condr_core::protocol::{BrowseDirectory, FilesRequest, RepositorySettings};
use condr_core::{WorktreeFolder, WorktreeSetup};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState};
use rust_i18n::t;

/// One From branch row: its name, and the folder of a worktree it is checked out in.
#[derive(Clone)]
pub(super) struct BranchItem {
    name: SharedString,
    folder: Option<SharedString>,
}

impl SelectItem for BranchItem {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &SharedString {
        &self.name
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        h_flex()
            .w_full()
            .gap_3()
            .justify_between()
            .child(div().min_w_0().truncate().child(self.name.clone()))
            .children(self.folder.clone().map(|folder| {
                div()
                    .flex_none()
                    .text_color(cx.theme().muted_foreground)
                    .child(folder)
            }))
    }
}

/// The open New Worktree form, in the dialog or in a Task's Start.
pub(super) struct NewWorktreeForm {
    pub(super) key: ConnectionKey,
    /// The repository's Workspace, and its Root, which the remembered location is under.
    pub(super) parent: WorkspaceId,
    parent_root: PathBuf,
    /// The repository's own branch: what From opens on, and checked out in its Root.
    parent_branch: Option<String>,
    /// The window the fields live in, where an answer refills From.
    window: AnyWindowHandle,
    from: Entity<SelectState<SearchableVec<BranchItem>>>,
    pub(super) new_branch: bool,
    pub(super) branch: Entity<InputState>,
    pub(super) name: Entity<InputState>,
    /// The name the branch last suggested; a name that differs is the person's own.
    derived_name: String,
    location: Option<PathBuf>,
    /// The folders already in `location`, once the Server listed them.
    taken: Option<HashSet<String>>,
    lookup: Option<u64>,
    pub(super) setup_open: bool,
    /// `None` follows the default: the include file exists; the setup is approved.
    copy_include: Option<bool>,
    run_setup: Option<bool>,
    /// What the dialog's worktree opens as; a Task's Start asks for itself (ADR 0115).
    pub(super) opens: OpensAs,
    _subscriptions: Vec<Subscription>,
}

/// What the form sends, once every field holds.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct NewWorktree {
    pub(super) branch: String,
    pub(super) start: Option<String>,
    /// The Server joins the name to the Location with its own separator.
    pub(super) folder: WorktreeFolder,
    pub(super) copy_include: bool,
    pub(super) setup: WorktreeSetup,
}

/// Why a field does not hold, under it; a blank field only keeps Create off.
#[derive(Clone, Debug, Default)]
struct FieldErrors {
    blank: bool,
    from: Option<String>,
    branch: Option<String>,
    name: Option<String>,
}

impl FieldErrors {
    fn any(&self) -> bool {
        self.blank || self.from.is_some() || self.branch.is_some() || self.name.is_some()
    }
}

/// `origin/feat/x`'s local name, `feat/x`; a local branch's own.
fn local_name<'a>(branches: Option<&GitBranches>, branch: &'a str) -> &'a str {
    match branches {
        Some(branches) if branches.remote.iter().any(|remote| remote == branch) => {
            branch.split_once('/').map_or(branch, |(_, name)| name)
        }
        _ => branch,
    }
}

impl NewWorktreeForm {
    fn selected_from(&self, cx: &App) -> Option<String> {
        self.from
            .read(cx)
            .selected_value()
            .map(|value| value.to_string())
    }

    /// The branch the worktree checks out: the new one typed, else From's local name.
    fn target_branch(&self, branches: Option<&GitBranches>, cx: &App) -> Option<String> {
        if self.new_branch {
            let typed = self.branch.read(cx).value().trim().to_owned();
            return (!typed.is_empty()).then_some(typed);
        }
        let from = self.selected_from(cx)?;
        Some(local_name(branches, &from).to_owned())
    }

    /// The folder a worktree has `branch` checked out in, the repository's Root among them.
    fn checked_out_in(&self, branches: Option<&GitBranches>, branch: &str) -> Option<PathBuf> {
        if self.parent_branch.as_deref() == Some(branch) {
            return Some(self.parent_root.clone());
        }
        branches?
            .worktrees
            .iter()
            .find(|worktree| worktree.branch.as_deref() == Some(branch))
            .map(|worktree| worktree.root.clone())
    }

    fn copies_include(&self, settings: Option<&RepositorySettings>) -> bool {
        let exists = settings.is_some_and(|settings| settings.include.is_some());
        exists && self.copy_include.unwrap_or(true)
    }

    fn runs_setup(&self, settings: Option<&RepositorySettings>) -> bool {
        let Some(settings) = settings.filter(|settings| settings.runs_setup.is_some()) else {
            return false;
        };
        self.run_setup.unwrap_or(settings.setup_approved)
    }

    /// What Create sends, or why a field does not hold.
    fn check(
        &self,
        branches: Option<&GitBranches>,
        settings: Option<Result<&RepositorySettings, &String>>,
        cx: &App,
    ) -> Result<NewWorktree, FieldErrors> {
        let mut errors = FieldErrors::default();
        // Until they come, what Create would copy and run is not known.
        errors.blank |= settings.is_none();
        let settings = settings.and_then(Result::ok);
        let from = self.selected_from(cx);
        let branch = self.target_branch(branches, cx);
        match (&from, &branch) {
            (None, _) => errors.from = Some(t!("dialogs.new_worktree.from_missing").into_owned()),
            (Some(_), None) => errors.blank = true,
            (Some(from), Some(branch)) => {
                let local = branches.is_some_and(|branches| branches.local.contains(branch));
                if self.new_branch && local {
                    errors.branch = Some(
                        t!("dialogs.new_worktree.branch_exists", branch = branch).into_owned(),
                    );
                } else if !self.new_branch && from != branch && local {
                    // A remote branch whose local namesake exists: that one is checked out.
                    errors.from = Some(
                        t!("dialogs.new_worktree.branch_exists", branch = branch).into_owned(),
                    );
                } else if !self.new_branch
                    && let Some(folder) = self.checked_out_in(branches, branch)
                {
                    let folder = folder.file_name().map_or_else(
                        || folder.display().to_string(),
                        |name| name.to_string_lossy().into_owned(),
                    );
                    errors.from = Some(
                        t!(
                            "dialogs.new_worktree.checked_out",
                            branch = branch,
                            folder = folder
                        )
                        .into_owned(),
                    );
                }
            }
        }
        let name = self.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            errors.blank = true;
        } else if let Err(reason) = condr_core::validate_directory_name(&name) {
            errors.name = Some(crate::widgets::dialogs::directory_name_error(reason));
        } else if self
            .taken
            .as_ref()
            .is_some_and(|taken| taken.contains(&name))
        {
            errors.name = Some(t!("dialogs.new_worktree.name_taken", name = name).into_owned());
        }
        // Still loading, as the field says.
        errors.blank |= self.location.is_none();
        if errors.any() {
            return Err(errors);
        }
        let (Some(from), Some(branch), Some(location)) = (from, branch, &self.location) else {
            return Err(errors);
        };
        Ok(NewWorktree {
            start: self.new_branch.then_some(from),
            branch,
            folder: WorktreeFolder {
                location: location.clone(),
                name,
            },
            copy_include: self.copies_include(settings),
            // The setup as shown: the Server skips one the file changed since.
            setup: match settings.and_then(|settings| settings.runs_setup.clone()) {
                Some(command) if self.runs_setup(settings) => WorktreeSetup::Run(Some(command)),
                _ => WorktreeSetup::Skip,
            },
        })
    }

    /// From's rows, local branches then remote ones, each with where it is checked out.
    fn sync_from(&self, branches: &GitBranches, window: &mut Window, cx: &mut App) {
        let kept = self
            .selected_from(cx)
            .or_else(|| self.parent_branch.clone());
        let items: Vec<BranchItem> = branches
            .local
            .iter()
            .chain(&branches.remote)
            .map(|branch| BranchItem {
                name: branch.clone().into(),
                folder: self
                    .checked_out_in(Some(branches), branch)
                    .and_then(|folder| {
                        folder
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                    })
                    .map(Into::into),
            })
            .collect();
        let selected = kept
            .and_then(|kept| items.iter().position(|item| item.name == kept))
            .or((!items.is_empty()).then_some(0));
        self.from.update(cx, |from, cx| {
            from.set_items(SearchableVec::new(items), window, cx);
            from.set_selected_index(selected.map(IndexPath::new), window, cx);
        });
    }

    /// The name follows the branch until the person writes one of their own.
    fn follow_name(&mut self, branches: Option<&GitBranches>, window: &mut Window, cx: &mut App) {
        if self.name.read(cx).value() != self.derived_name {
            return;
        }
        let Some(branch) = self.target_branch(branches, cx) else {
            return;
        };
        let derived = condr_core::worktree_folder_name(&branch);
        self.derived_name = derived.clone();
        self.name
            .update(cx, |input, cx| input.set_value(derived, window, cx));
    }
}

impl Condr {
    /// Makes the form for a new worktree of `parent`'s repository: From opens on `from`,
    /// else the repository's own branch, and `branch` ticks New branch with that name.
    pub(super) fn new_worktree_form(
        &mut self,
        key: ConnectionKey,
        parent: WorkspaceId,
        from: Option<String>,
        branch: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Rc<RefCell<NewWorktreeForm>>> {
        let connection = self.connection(key)?;
        let parent_root = connection
            .session()?
            .workspace(parent)?
            .root_directory()
            .to_path_buf();
        let parent_branch = connection
            .model
            .workspace_git()
            .get(&parent)
            .and_then(|git| git.root_repository())
            .and_then(|own| own.branch.clone());
        let remembered = connection
            .model
            .server_id()
            .and_then(|server| self.remembered.servers.get(&server))
            .and_then(|server| server.worktree_locations.get(&parent_root))
            .cloned();
        self.list_branches(key, parent, true);
        self.request_repository_settings(key, parent);
        let opening = from.clone().or_else(|| parent_branch.clone());
        let items: Vec<BranchItem> = opening
            .iter()
            .map(|name| BranchItem {
                name: name.clone().into(),
                folder: None,
            })
            .collect();
        let selected = (!items.is_empty()).then(|| IndexPath::new(0));
        let from_state = cx.new(|cx| {
            SelectState::new(SearchableVec::new(items), selected, window, cx).searchable(true)
        });
        // The repository's own branch is checked out in its Root: a new one starts from it.
        let new_branch = branch.as_ref().is_some_and(|branch| !branch.is_empty())
            || from.is_none()
            || from == parent_branch;
        let branch = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("dialogs.new_worktree.branch_placeholder"))
                .default_value(branch.unwrap_or_default())
        });
        let name = cx.new(|cx| InputState::new(window, cx));
        let form = Rc::new(RefCell::new(NewWorktreeForm {
            key,
            parent,
            parent_root,
            parent_branch,
            window: window.window_handle(),
            from: from_state,
            new_branch,
            branch,
            name,
            derived_name: String::new(),
            location: None,
            taken: None,
            lookup: None,
            setup_open: false,
            copy_include: None,
            run_setup: None,
            opens: if self.opens_chat(key) {
                OpensAs::Chat
            } else {
                OpensAs::Terminal
            },
            _subscriptions: Vec::new(),
        }));
        // Each holds its own form: the dialog's and a Task's can be open together.
        let own = Rc::downgrade(&form);
        let typed = own.clone();
        let subscriptions = vec![
            cx.subscribe_in(
                &form.borrow().from.clone(),
                window,
                move |this, _, _: &SelectEvent<SearchableVec<BranchItem>>, window, cx| {
                    if let Some(form) = own.upgrade() {
                        this.new_worktree_changed(&form, window, cx);
                    }
                },
            ),
            cx.subscribe_in(
                &form.borrow().branch.clone(),
                window,
                move |this, input, event: &InputEvent, window, cx| {
                    let Some(form) = typed
                        .upgrade()
                        .filter(|_| matches!(event, InputEvent::Change))
                    else {
                        return;
                    };
                    let typed = input.read(cx).value().to_string();
                    let cleaned = condr_core::clean_branch_name(&typed);
                    if cleaned != typed {
                        input.update(cx, |input, cx| input.set_value(cleaned.clone(), window, cx));
                    }
                    // New branch alone enables the field: clearing it to retype keeps it ticked.
                    this.new_worktree_changed(&form, window, cx);
                },
            ),
            cx.subscribe(
                &form.borrow().name.clone(),
                |_, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                },
            ),
        ];
        form.borrow_mut()._subscriptions = subscriptions;
        if let Some(Ok(branches)) = self
            .branch_source_for(key, parent)
            .and_then(|source| source.listed.clone())
        {
            form.borrow().sync_from(&branches, window, cx);
        }
        form.borrow_mut().follow_name(None, window, cx);
        match remembered {
            Some(location) => self.set_new_worktree_location(&form, location),
            None => self.follow_worktree_location_of(&form),
        }
        Some(form)
    }

    /// The open forms: Create Worktree's and the Task page's New worktree.
    fn worktree_forms(&self) -> Vec<Rc<RefCell<NewWorktreeForm>>> {
        self.new_worktree
            .iter()
            .chain(
                self.tasks
                    .form
                    .as_ref()
                    .and_then(|form| form.start.worktree.as_ref()),
            )
            .cloned()
            .collect()
    }

    /// The open forms for `key`'s `parent`.
    fn new_worktree_for(
        &self,
        key: ConnectionKey,
        parent: WorkspaceId,
    ) -> Vec<Rc<RefCell<NewWorktreeForm>>> {
        let mut forms = self.worktree_forms();
        forms.retain(|form| form.borrow().key == key && form.borrow().parent == parent);
        forms
    }

    fn new_worktree_changed(
        &mut self,
        form: &Rc<RefCell<NewWorktreeForm>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (key, parent) = (form.borrow().key, form.borrow().parent);
        let branches = self.listed_branches(key, parent).cloned();
        form.borrow_mut().follow_name(branches.as_ref(), window, cx);
        cx.notify();
    }

    /// A listing for the open form: From's rows follow it.
    pub(super) fn new_worktree_branches_landed(
        &mut self,
        key: ConnectionKey,
        parent: WorkspaceId,
        branches: GitBranches,
        cx: &mut App,
    ) {
        for form in self.new_worktree_for(key, parent) {
            let window = form.borrow().window;
            let branches = branches.clone();
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| {
                    form.borrow().sync_from(&branches, window, cx);
                });
            });
        }
    }

    /// Settings for the open forms' repository arrived: a form with no location yet takes
    /// the Server's.
    pub(super) fn worktree_settings_landed(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
    ) {
        for form in self.new_worktree_for(key, workspace_id) {
            self.follow_worktree_location_of(&form);
        }
        // A form opened from a worktree keys its settings by that Workspace, which a save in
        // Settings under the repository's own does not replace.
        if let Some(parent) = self
            .new_worktree
            .as_ref()
            .map(|form| (form.borrow().key, form.borrow().parent))
            .filter(|&(form_key, parent)| form_key == key && parent != workspace_id)
            .map(|(_, parent)| parent)
        {
            self.request_repository_settings(key, parent);
        }
    }

    fn follow_worktree_location_of(&mut self, form: &Rc<RefCell<NewWorktreeForm>>) {
        let (key, parent) = (form.borrow().key, form.borrow().parent);
        if form.borrow().location.is_some() {
            return;
        }
        let location = self
            .connection(key)
            .and_then(|connection| connection.repositories.settings(parent))
            .and_then(|answer| answer.as_ref().ok())
            .map(|settings| settings.worktree_location.clone());
        if let Some(location) = location {
            self.set_new_worktree_location(form, location);
        }
    }

    fn set_new_worktree_location(
        &mut self,
        form: &Rc<RefCell<NewWorktreeForm>>,
        location: PathBuf,
    ) {
        let key = form.borrow().key;
        {
            let mut form = form.borrow_mut();
            form.location = Some(location.clone());
            form.taken = None;
            form.lookup = None;
        }
        let Some(connection) = self
            .connection_mut(key)
            .filter(|connection| connection.status == ConnectionStatus::Connected)
        else {
            return;
        };
        if let Some(request_id) =
            connection
                .outbox
                .call(FilesRequest::BrowseDirectory(BrowseDirectory {
                    path: location,
                }))
        {
            form.borrow_mut().lookup = Some(request_id);
        }
    }

    /// The folders in the chosen location, which the name must not be; says whether the
    /// answer was the form's. A location not made yet has none.
    pub(super) fn apply_worktree_location_lookup(
        &mut self,
        key: ConnectionKey,
        request_id: u64,
        result: &Result<BrowsedDirectory, String>,
    ) -> bool {
        let Some(form) = self
            .worktree_forms()
            .into_iter()
            .find(|form| form.borrow().key == key && form.borrow().lookup == Some(request_id))
        else {
            return false;
        };
        let mut form = form.borrow_mut();
        form.lookup = None;
        form.taken = Some(match result {
            Ok(browsed) => browsed
                .listing
                .entries
                .iter()
                .map(|entry| entry.name.clone())
                .collect(),
            Err(_) => HashSet::new(),
        });
        true
    }

    fn change_new_worktree_location(
        &mut self,
        form: &Rc<RefCell<NewWorktreeForm>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = form.borrow().key;
        let chosen = Rc::downgrade(form);
        let repository = form
            .borrow()
            .parent_root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.prompt_directory_on(
            key,
            t!(
                "dialogs.new_worktree.choose_location",
                repository = repository
            )
            .into_owned(),
            t!("dialogs.new_worktree.choose"),
            move |this, location, _, cx| {
                // Still open: a form closed meanwhile is gone.
                if let Some(form) = chosen.upgrade()
                    && this
                        .worktree_forms()
                        .iter()
                        .any(|open| Rc::ptr_eq(open, &form))
                {
                    this.set_new_worktree_location(&form, location);
                    cx.notify();
                }
            },
            window,
            cx,
        );
    }

    /// What the open form for `key`'s `parent` sends, or why it cannot yet.
    pub(super) fn check_new_worktree(
        &self,
        form: &NewWorktreeForm,
        cx: &App,
    ) -> Result<NewWorktree, ()> {
        let branches = self.listed_branches(form.key, form.parent);
        let settings = self.worktree_form_settings(form);
        form.check(branches, settings, cx).map_err(|_| ())
    }

    /// The repository's settings: `None` until they come, then what reading them said.
    fn worktree_form_settings(
        &self,
        form: &NewWorktreeForm,
    ) -> Option<Result<&RepositorySettings, &String>> {
        Some(
            self.connection(form.key)?
                .repositories
                .settings(form.parent)?
                .as_ref(),
        )
    }

    /// Keeps where this worktree went as where the repository's next one goes.
    pub(super) fn remember_worktree_location(
        &mut self,
        form: &NewWorktreeForm,
        created: &NewWorktree,
        cx: &mut Context<Self>,
    ) {
        let Some(server) = self
            .connection(form.key)
            .and_then(|connection| connection.model.server_id())
        else {
            return;
        };
        self.remember(cx, |state| {
            state
                .servers
                .entry(server)
                .or_default()
                .worktree_locations
                .insert(form.parent_root.clone(), created.folder.location.clone());
        });
    }

    /// A Task's New worktree: the form over the repository's open Workspace, New branch
    /// ticked with `branch`, the name the Server's rule gives the Task.
    pub(super) fn task_worktree_form(
        &mut self,
        key: ConnectionKey,
        repository: Option<&std::path::Path>,
        branch: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Rc<RefCell<NewWorktreeForm>>> {
        let parent = self
            .connection(key)?
            .session()?
            .workspace_by_root(repository?)?
            .id();
        self.new_worktree_form(key, parent, None, Some(branch), window, cx)
    }

    /// Create Worktree on a repository's Workspace, and New Worktree from a branch of Git
    /// Graph's, which opens on that branch.
    pub(super) fn prompt_create_worktree_on(
        &mut self,
        key: ConnectionKey,
        parent: WorkspaceId,
        from: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.new_worktree_form(key, parent, from, None, window, cx) else {
            return;
        };
        self.new_worktree = Some(form.clone());
        let owner = cx.weak_entity();
        // Typing names a new branch, as in IDEA; From keeps its choice.
        let focus = form.borrow().branch.clone();
        window.defer(cx, move |window, cx| {
            window.open_modal(cx, move |dialog, window, cx| {
                let (content_owner, footer_owner, ok_owner, close_owner) =
                    (owner.clone(), owner.clone(), owner.clone(), owner.clone());
                let (content_form, footer_form, ok_form, close_form) =
                    (form.clone(), form.clone(), form.clone(), form.clone());
                let valid = footer_owner.upgrade().is_some_and(|condr| {
                    condr
                        .read(cx)
                        .check_new_worktree(&footer_form.borrow(), cx)
                        .is_ok()
                });
                dialog
                    .title(t!("dialogs.create_worktree"))
                    // Its rows are text: the width follows the interface font.
                    .w(rems(35.).to_pixels(window.rem_size()))
                    .content(move |body, _, cx| {
                        let Some(condr) = content_owner.upgrade() else {
                            return body;
                        };
                        let condr = condr.read(cx);
                        body.child(
                            v_flex()
                                .gap_3()
                                .child(render_new_worktree(
                                    condr,
                                    content_owner.clone(),
                                    &content_form,
                                    cx,
                                ))
                                .child(render_opens_as(condr, &content_form, cx)),
                        )
                    })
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
                                    .disabled(!valid)
                                    .label(t!("dialogs.new_worktree.submit"))
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(
                                            Box::new(Confirm { secondary: false }),
                                            cx,
                                        )
                                    }),
                            )
                            .takes_enter(),
                    )
                    .on_ok(move |_, window, cx| {
                        ok_owner
                            .update(cx, |this, cx| {
                                this.create_new_worktree(&ok_form, window, cx)
                            })
                            .unwrap_or(true)
                    })
                    .on_close(move |_, _, cx| {
                        let _ = close_owner.update(cx, |this, _| {
                            if this
                                .new_worktree
                                .as_ref()
                                .is_some_and(|open| Rc::ptr_eq(open, &close_form))
                            {
                                this.new_worktree = None;
                            }
                        });
                    })
            });
            focus.update(cx, |branch, cx| branch.focus(window, cx));
        });
    }

    /// Create and Open Worktree: says whether the dialog closes.
    fn create_new_worktree(
        &mut self,
        form: &Rc<RefCell<NewWorktreeForm>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Ok(created) = self.check_new_worktree(&form.borrow(), cx) else {
            return false;
        };
        let (key, parent) = (form.borrow().key, form.borrow().parent);
        self.remember_worktree_location(&form.borrow(), &created, cx);
        let chat = (form.borrow().opens == OpensAs::Chat)
            .then(|| self.new_chat_agent(key).ok())
            .flatten();
        self.send_presenting_layout_to(
            key,
            LayoutCommand::CreateWorktree {
                parent_workspace_id: parent,
                branch: created.branch,
                start: created.start,
                setup: created.setup,
                folder: Some(created.folder),
                copy_include: created.copy_include,
                chat,
            },
            window,
            cx,
        );
        self.branch_source = None;
        self.new_worktree = None;
        true
    }
}

fn label(text: impl Into<SharedString>) -> Div {
    div()
        .w(rems(7.))
        .flex_none()
        .pt_1()
        .text_sm()
        .child(text.into())
}

/// The dialog's Terminal or Chat, at first what "New tab opens" says.
fn render_opens_as(condr: &Condr, form: &Rc<RefCell<NewWorktreeForm>>, cx: &App) -> AnyElement {
    let (key, opens) = (form.borrow().key, form.borrow().opens);
    let form = form.clone();
    h_flex()
        .w_full()
        .gap_3()
        .child(label(t!("new_chat.opens_as")).pt_0())
        .child(opens_as_choice(
            "new-worktree-opens",
            opens,
            condr.no_chat_reason(key),
            move |opens, _, cx| {
                form.borrow_mut().opens = opens;
                cx.refresh_windows();
            },
            cx,
        ))
        .into_any_element()
}

/// The form's fields, out of what the Server listed and Repository Settings read.
pub(super) fn render_new_worktree(
    condr: &Condr,
    owner: WeakEntity<Condr>,
    form: &Rc<RefCell<NewWorktreeForm>>,
    cx: &App,
) -> AnyElement {
    let owner = &owner;
    let state = form.borrow();
    let theme = cx.theme();
    let source = condr.branch_source_for(state.key, state.parent);
    let listed = source.and_then(|source| source.listed.as_ref());
    let branches = listed.and_then(|listed| listed.as_ref().ok());
    let settings = condr.worktree_form_settings(&state);
    let errors = state
        .check(branches, settings, cx)
        .err()
        .unwrap_or_default();
    let muted = |text: SharedString| {
        div()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    let row = |label_element: AnyElement, field: AnyElement, error: Option<String>| {
        h_flex()
            .w_full()
            .items_start()
            .gap_3()
            .child(label_element)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(field)
                    .children(field_error(error, cx)),
            )
    };
    let fetch_note = match (source, listed) {
        (Some(source), _) if source.fetching.is_some() => {
            Some(muted(t!("dialogs.worktree.fetching").into()))
        }
        (_, Some(Ok(branches))) => branches
            .fetch_error
            .as_ref()
            .map(|error| muted(t!("dialogs.worktree.fetch_failed", error = error.clone()).into())),
        (_, Some(Err(error))) => Some(muted(error.clone().into())),
        _ => None,
    };
    let from = v_flex()
        .gap_1()
        .child(
            div()
                .debug_selector(|| "new-worktree-from".into())
                .child(Select::new(&state.from).small()),
        )
        .children(fetch_note)
        .into_any_element();
    let new_branch_toggle = {
        let (owner, form) = (owner.clone(), form.clone());
        div()
            .debug_selector(|| "new-worktree-new-branch".into())
            .child(
                Checkbox::new("new-worktree-new-branch")
                    .label(SharedString::from(
                        t!("dialogs.new_worktree.new_branch").into_owned(),
                    ))
                    .checked(state.new_branch)
                    .on_click(move |checked, window, cx| {
                        form.borrow_mut().new_branch = *checked;
                        // The branch it makes is now another: the Name follows it.
                        let _ = owner
                            .update(cx, |this, cx| this.new_worktree_changed(&form, window, cx));
                    }),
            )
            .into_any_element()
    };
    let branch = div()
        .debug_selector(|| "new-worktree-branch".into())
        .child(
            Input::new(&state.branch)
                .small()
                .disabled(!state.new_branch),
        )
        .into_any_element();
    let name = div()
        .debug_selector(|| "new-worktree-name".into())
        .child(Input::new(&state.name).small())
        .into_any_element();
    let location = {
        let (owner, form) = (owner.clone(), form.clone());
        h_flex()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    // A path's last directories say the most, as New Workspace's.
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_start()
                    .debug_selector(|| "new-worktree-location".into())
                    .child(state.location.as_ref().map_or_else(
                        || t!("directory.loading").into_owned(),
                        |location| location.display().to_string(),
                    )),
            )
            .child(
                Button::new("new-worktree-location-change")
                    .label(t!("dialogs.new_worktree.change"))
                    .small()
                    .outline()
                    .on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.change_new_worktree_location(&form, window, cx)
                        });
                    }),
            )
            .into_any_element()
    };
    v_flex()
        .debug_selector(|| "new-worktree".into())
        .gap_3()
        .child(row(
            label(t!("dialogs.new_worktree.from")).into_any_element(),
            from,
            errors.from.clone(),
        ))
        .child(row(
            div()
                .w(rems(7.))
                .flex_none()
                .child(new_branch_toggle)
                .into_any_element(),
            branch,
            errors.branch.clone(),
        ))
        .child(row(
            label(t!("dialogs.new_worktree.name")).into_any_element(),
            name,
            errors.name.clone(),
        ))
        .child(row(
            label(t!("dialogs.new_worktree.location")).into_any_element(),
            location,
            None,
        ))
        .child(render_setup_section(owner, form, &state, settings, cx))
        .into_any_element()
}

/// Copy local project setup: folded to what is on, as IDEA's; its links open Settings on
/// the repository, closing the dialog first; a Task's Start stays and reads the repository
/// again.
fn render_setup_section(
    owner: &WeakEntity<Condr>,
    form: &Rc<RefCell<NewWorktreeForm>>,
    state: &NewWorktreeForm,
    settings: Option<Result<&RepositorySettings, &String>>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let read = settings.and_then(Result::ok);
    let copies = state.copies_include(read);
    let runs = state.runs_setup(read);
    let on = usize::from(copies) + usize::from(runs);
    let header = {
        let form = form.clone();
        h_flex()
            .id("new-worktree-setup-toggle")
            .debug_selector(|| "new-worktree-setup-toggle".into())
            .gap_1()
            .cursor_pointer()
            .text_sm()
            .child(
                Icon::new(if state.setup_open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .small(),
            )
            .child(t!("dialogs.new_worktree.setup_section"))
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(format!("{on}/2")),
            )
            .on_click(move |_, _, cx| {
                let open = form.borrow().setup_open;
                form.borrow_mut().setup_open = !open;
                cx.refresh_windows();
            })
    };
    if !state.setup_open {
        return header.into_any_element();
    }
    let (key, parent) = (state.key, state.parent);
    let open_settings = |id: &'static str, label: SharedString| {
        let (owner, form) = (owner.clone(), form.clone());
        Button::new(id)
            .debug_selector(move || id.into())
            .label(label)
            .link()
            .small()
            .on_click(move |_, window, cx| {
                // Settings takes the focus, which would leave the dialog unable to cancel.
                let in_dialog = window.has_active_dialog(cx);
                if in_dialog {
                    window.close_dialog(cx);
                }
                let _ = owner.update(cx, |this, cx| {
                    // `close_dialog` skips the dialog's own `on_close`.
                    if in_dialog
                        && this
                            .new_worktree
                            .as_ref()
                            .is_some_and(|open| Rc::ptr_eq(open, &form))
                    {
                        this.new_worktree = None;
                    }
                    this.open_repository_settings(key, parent, window, cx)
                });
            })
    };
    let settings = match settings {
        Some(Ok(settings)) => settings,
        // Unread, Create copies and runs nothing; the reason is the Server's own.
        unread => {
            return v_flex()
                .gap_2()
                .child(header)
                .child(
                    div()
                        .pl_5()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(match unread {
                            Some(Err(error)) => SharedString::from(error.clone()),
                            _ => t!("settings.repositories.loading").into(),
                        }),
                )
                .into_any_element();
        }
    };
    let include_exists = settings.include.is_some();
    let include = {
        let form = form.clone();
        h_flex()
            .gap_2()
            .child(
                Checkbox::new("new-worktree-copy-include")
                    .label(SharedString::from(
                        t!("dialogs.new_worktree.copy_include").into_owned(),
                    ))
                    .checked(copies)
                    .disabled(!include_exists)
                    .on_click(move |checked, _, cx| {
                        form.borrow_mut().copy_include = Some(*checked);
                        cx.refresh_windows();
                    }),
            )
            .child(if include_exists {
                open_settings(
                    "new-worktree-include-edit",
                    t!("dialogs.new_worktree.edit").into(),
                )
            } else {
                open_settings("new-worktree-include-create", t!("dialogs.create").into())
            })
    };
    let setup = match settings.runs_setup.as_deref() {
        None => h_flex()
            .gap_2()
            .child(
                Checkbox::new("new-worktree-run-setup")
                    .label(SharedString::from(
                        t!("dialogs.new_worktree.run_setup").into_owned(),
                    ))
                    .checked(false)
                    .disabled(true),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(t!("dialogs.new_worktree.setup_none")),
            )
            .child(open_settings(
                "new-worktree-setup-configure",
                t!("dialogs.new_worktree.configure").into(),
            ))
            .into_any_element(),
        Some(command) => {
            let form = form.clone();
            v_flex()
                .gap_1()
                .debug_selector(|| "new-worktree-run-setup".into())
                .child(
                    Checkbox::new("new-worktree-run-setup")
                        .label(SharedString::from(
                            t!("dialogs.new_worktree.run_setup").into_owned(),
                        ))
                        .checked(runs)
                        .on_click(move |checked, _, cx| {
                            form.borrow_mut().run_setup = Some(*checked);
                            cx.refresh_windows();
                        }),
                )
                .child(
                    v_flex()
                        .pl_6()
                        .gap_0p5()
                        // All of it: ticking approves what is shown (ADR 0084).
                        .child(
                            div()
                                .debug_selector(|| "new-worktree-setup-command".into())
                                .font_family(theme.mono_font_family.clone())
                                .text_size(theme.mono_font_size)
                                .child(command.trim_end().to_owned()),
                        )
                        .when(!settings.setup_approved, |lines| {
                            lines.child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(t!("dialogs.new_worktree.setup_unapproved")),
                            )
                        }),
                )
                .into_any_element()
        }
    };
    v_flex()
        .gap_2()
        .child(header)
        .child(v_flex().pl_5().gap_2().child(include).child(setup))
        .into_any_element()
}
