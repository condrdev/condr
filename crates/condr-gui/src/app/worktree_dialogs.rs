//! Create Worktree and Open Existing Worktree (ADR 0083): what the repository has, as its
//! Server lists it, picked from in a dialog. The listing comes at once and again after the
//! Server's `git fetch`, which replaces it; Task Start's New worktree picks the same way.

use super::dialogs::{field_error, open_form_dialog};
use super::*;
use condr_core::GitBranches;
use gpui_kit::component::select::{SearchableVec, Select, SelectState};
use rust_i18n::t;

/// How many existing branches the field suggests under itself.
const SUGGESTIONS: usize = 5;

/// What the open worktree dialog or Task form lists; the next one replaces it.
#[derive(Clone)]
pub(super) struct BranchSource {
    key: ConnectionKey,
    workspace_id: WorkspaceId,
    /// The listing asked for without a fetch, and the one after it while it runs.
    quick: u64,
    fetching: Option<u64>,
    listed: Option<Result<GitBranches, String>>,
    /// The start picker each answer refills, in the window it was made in.
    choice: Option<(AnyWindowHandle, std::rc::Weak<RefCell<WorktreeChoice>>)>,
}

/// What the typed branch name means for the repository.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum BranchPlan {
    /// A local branch: checked out as it is, from no start point.
    CheckOut,
    /// Only a remote has it: made from that remote branch, which it tracks.
    Track(String),
    New,
}

pub(super) fn branch_plan(branches: &GitBranches, typed: &str) -> BranchPlan {
    let typed = typed.trim();
    if branches.local.iter().any(|branch| branch == typed) {
        return BranchPlan::CheckOut;
    }
    // As the Server picks: `origin`'s, else the only remote's (ADR 0083).
    let remote: Vec<&String> = branches
        .remote
        .iter()
        .filter(|remote| {
            remote
                .split_once('/')
                .is_some_and(|(_, branch)| branch == typed)
        })
        .collect();
    match remote.as_slice() {
        [only] => BranchPlan::Track((*only).clone()),
        many => many
            .iter()
            .find(|remote| remote.starts_with("origin/"))
            .map_or(BranchPlan::New, |origin| {
                BranchPlan::Track((*origin).clone())
            }),
    }
}

/// The branch and start fields of a new worktree.
pub(super) struct WorktreeChoice {
    pub(super) branch: Entity<InputState>,
    start: Entity<SelectState<SearchableVec<SharedString>>>,
    /// The parent's branch, the start it opens with.
    default_start: Option<String>,
}

impl WorktreeChoice {
    pub(super) fn new(
        branch: Entity<InputState>,
        default_start: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let items: Vec<SharedString> = default_start.iter().cloned().map(Into::into).collect();
        let selected = (!items.is_empty()).then(|| IndexPath::new(0));
        let start = cx.new(|cx| SelectState::new(SearchableVec::new(items), selected, window, cx));
        Self {
            branch,
            start,
            default_start,
        }
    }

    /// The start point to send: none when the branch exists or only a remote has it.
    pub(super) fn start(&self, branches: Option<&GitBranches>, cx: &App) -> Option<String> {
        let typed = self.branch.read(cx).value();
        if branches.is_some_and(|branches| branch_plan(branches, &typed) != BranchPlan::New) {
            return None;
        }
        let start = self
            .start
            .read(cx)
            .selected_value()
            .map(|value| value.to_string());
        // The parent's own branch is where a branch without a start forks anyway.
        start.filter(|start| Some(start) != self.default_start.as_ref())
    }

    /// Local branches then remote ones, the parent's first, and the selection kept.
    fn sync(&self, branches: &GitBranches, window: &mut Window, cx: &mut App) {
        let kept = self.start.read(cx).selected_value().cloned();
        let mut items: Vec<SharedString> = Vec::new();
        items.extend(self.default_start.iter().cloned().map(Into::into));
        for branch in branches.local.iter().chain(&branches.remote) {
            if Some(branch) != self.default_start.as_ref() {
                items.push(branch.clone().into());
            }
        }
        let selected = kept
            .and_then(|kept| items.iter().position(|item| *item == kept))
            .or((!items.is_empty()).then_some(0));
        self.start.update(cx, |start, cx| {
            start.set_items(SearchableVec::new(items), window, cx);
            start.set_selected_index(selected.map(IndexPath::new), window, cx);
        });
    }
}

impl Condr {
    /// Asks the Server for the repository's branches at once and again after a fetch,
    /// which Open Existing Worktree has no use for.
    pub(super) fn list_branches(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        fetch: bool,
    ) {
        let ask = |this: &mut Self, fetch: bool| {
            this.send_request(key, |server_id, session_id, request_id| {
                ClientMessage::GitBranches {
                    server_id,
                    session_id,
                    request_id,
                    workspace_id,
                    fetch,
                    start: None,
                }
            })
        };
        let quick = ask(self, false).unwrap_or_default();
        let fetching = fetch.then(|| ask(self, true)).flatten();
        self.branch_source = Some(BranchSource {
            key,
            workspace_id,
            quick,
            fetching,
            listed: None,
            choice: None,
        });
    }

    /// Makes the branch and start fields for the listing just asked for, whose answers
    /// refill its start picker.
    pub(super) fn worktree_choice(
        &mut self,
        branch: Entity<InputState>,
        default_start: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<RefCell<WorktreeChoice>> {
        let choice = Rc::new(RefCell::new(WorktreeChoice::new(
            branch,
            default_start,
            window,
            cx,
        )));
        if let Some(source) = self.branch_source.as_mut() {
            if let Some(Ok(branches)) = &source.listed {
                choice.borrow().sync(branches, window, cx);
            }
            source.choice = Some((window.window_handle(), Rc::downgrade(&choice)));
        }
        choice
    }

    /// An answer for the open dialog: the fetched one replaces the quick one, which never
    /// replaces it.
    pub(super) fn land_branches(
        &mut self,
        key: ConnectionKey,
        request_id: u64,
        result: Result<GitBranches, String>,
        cx: &mut App,
    ) -> bool {
        let Some(source) = self
            .branch_source
            .as_mut()
            .filter(|source| source.key == key)
        else {
            return false;
        };
        if source.fetching == Some(request_id) {
            source.fetching = None;
        } else if source.quick != request_id || source.fetching.is_none() && source.listed.is_some()
        {
            return false;
        }
        if let (Ok(branches), Some((window, choice))) = (&result, source.choice.clone()) {
            let branches = branches.clone();
            cx.defer(move |cx| {
                if let Some(choice) = choice.upgrade() {
                    let _ = window.update(cx, |_, window, cx| {
                        choice.borrow().sync(&branches, window, cx);
                    });
                }
            });
        }
        source.listed = Some(result);
        true
    }

    /// A Task's New worktree fields over its `branch` input, when its repository's
    /// Workspace is open, whose branches are then listed.
    pub(super) fn task_worktree_choice(
        &mut self,
        key: ConnectionKey,
        repository: Option<&std::path::Path>,
        branch: Entity<InputState>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<(WorkspaceId, Rc<RefCell<WorktreeChoice>>)> {
        let connection = self.connection(key)?;
        let workspace_id = connection.session()?.workspace_by_root(repository?)?.id();
        let default_start = connection
            .model
            .workspace_git
            .get(&workspace_id)
            .and_then(|git| git.root_repository())
            .and_then(|own| own.branch.clone());
        self.list_branches(key, workspace_id, true);
        Some((
            workspace_id,
            self.worktree_choice(branch, default_start, window, cx),
        ))
    }

    /// What the open dialog or Task form asked about `workspace_id`.
    pub(super) fn branch_source_for(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
    ) -> Option<&BranchSource> {
        self.branch_source
            .as_ref()
            .filter(|source| source.key == key && source.workspace_id == workspace_id)
    }

    /// The listing for `workspace_id` that the open dialog or Task form waits on.
    pub(super) fn listed_branches(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
    ) -> Option<&GitBranches> {
        self.branch_source_for(key, workspace_id)?
            .listed
            .as_ref()?
            .as_ref()
            .ok()
    }

    pub(super) fn prompt_create_worktree_on(
        &mut self,
        key: ConnectionKey,
        parent_workspace_id: WorkspaceId,
        workspace_name: String,
        parent_branch: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.list_branches(key, parent_workspace_id, true);
        let branch = cx.new(|cx| {
            InputState::new(window, cx).default_value(default_worktree_branch(&workspace_name))
        });
        let choice = self.worktree_choice(branch.clone(), parent_branch, window, cx);
        let owner = cx.weak_entity();
        let error = cx.new(|_| None::<String>);
        let content = {
            let (owner, error, choice) = (owner.clone(), error.clone(), choice.clone());
            move |_: &mut Window, cx: &mut App| {
                let Some(condr) = owner.upgrade() else {
                    return div().into_any_element();
                };
                let condr = condr.read(cx);
                v_flex()
                    .gap_3()
                    .child(render_worktree_choice(
                        condr.branch_source_for(key, parent_workspace_id),
                        &choice.borrow(),
                        cx,
                    ))
                    .children(field_error(error.read(cx).clone(), cx))
                    .into_any_element()
            }
        };
        let submit = move |window: &mut Window, cx: &mut App| {
            let branch = choice.borrow().branch.read(cx).value().trim().to_owned();
            if branch.is_empty() {
                return Err(t!("dialogs.enter_branch").to_string());
            }
            owner
                .update(cx, |this, cx| {
                    let start = choice
                        .borrow()
                        .start(this.listed_branches(key, parent_workspace_id), cx);
                    this.send_presenting_layout_to(
                        key,
                        LayoutCommand::CreateWorktree {
                            parent_workspace_id,
                            branch,
                            start,
                            setup: condr_core::protocol::WorktreeSetup::Ask,
                        },
                        window,
                        cx,
                    );
                    this.branch_source = None;
                })
                .map_err(|_| String::new())
        };
        window.defer(cx, move |window, cx| {
            open_form_dialog(
                t!("dialogs.create_worktree").into(),
                t!("dialogs.create").into(),
                error,
                content,
                submit,
                window,
                cx,
            );
            branch.update(cx, |input, cx| {
                input.focus(window, cx);
                input.select_all(window, cx);
            });
        });
    }

    /// The repository's linked worktrees to open, or to show when one is open already;
    /// Browse… picks any folder, as before ADR 0083.
    pub(super) fn choose_worktree_on(
        &mut self,
        key: ConnectionKey,
        parent_workspace_id: WorkspaceId,
        workspace_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.list_branches(key, parent_workspace_id, false);
        let owner = cx.weak_entity();
        let title: SharedString = t!(
            "dialogs.open_worktree_from",
            workspace = workspace_name.clone()
        )
        .into();
        window.defer(cx, move |window, cx| {
            window.open_dialog(cx, move |dialog, _, _| {
                let (owner, browse_owner) = (owner.clone(), owner.clone());
                let workspace_name = workspace_name.clone();
                dialog
                    .title(title.clone())
                    .content(move |body, _, cx| {
                        body.child(render_worktree_list(&owner, key, parent_workspace_id, cx))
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
                                Button::new("worktree-browse")
                                    .debug_selector(|| "worktree-browse".into())
                                    .label(t!("dialogs.browse"))
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        let name = workspace_name.clone();
                                        let _ = browse_owner.update(cx, |this, cx| {
                                            this.branch_source = None;
                                            this.choose_worktree_directory_on(
                                                key,
                                                parent_workspace_id,
                                                name,
                                                window,
                                                cx,
                                            );
                                        });
                                    }),
                            ),
                    )
            });
        });
    }
}

/// The branch field with the existing branches its text matches under it, then what the
/// branch starts from, out of `source`, the listing asked for this repository.
pub(super) fn render_worktree_choice(
    source: Option<&BranchSource>,
    choice: &WorktreeChoice,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let muted = |text: SharedString| {
        div()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    let typed = choice.branch.read(cx).value().trim().to_owned();
    let branches = source.and_then(|source| source.listed.as_ref());
    let listed = branches.and_then(|branches| branches.as_ref().ok());
    let suggestions: Vec<String> = listed
        .map(|branches| {
            let needle = typed.to_lowercase();
            // A remote branch a local one already has the name of would check that one out.
            let remote = branches.remote.iter().filter(|remote| {
                remote
                    .split_once('/')
                    .is_none_or(|(_, branch)| !branches.local.iter().any(|local| local == branch))
            });
            branches
                .local
                .iter()
                .chain(remote)
                .filter(|branch| **branch != typed && branch.to_lowercase().contains(&needle))
                .take(SUGGESTIONS)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let rows = suggestions.into_iter().map(|suggestion| {
        let input = choice.branch.clone();
        // A remote branch is checked out under its own name, tracking the remote.
        let name = listed
            .filter(|branches| branches.remote.contains(&suggestion))
            .and_then(|_| suggestion.split_once('/'))
            .map_or(suggestion.clone(), |(_, branch)| branch.to_owned());
        let id = format!("worktree-branch-{suggestion}");
        h_flex()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .h_7()
            .px_2()
            .rounded(theme.radius)
            .text_sm()
            .cursor_pointer()
            .hover(|row| row.bg(theme.list_hover))
            .child(suggestion)
            .on_click(move |_, window, cx| {
                input.update(cx, |input, cx| input.set_value(name.clone(), window, cx));
            })
    });
    let start: AnyElement = match listed.map(|branches| branch_plan(branches, &typed)) {
        Some(BranchPlan::CheckOut) => {
            muted(t!("dialogs.worktree.check_out", branch = typed).into()).into_any_element()
        }
        Some(BranchPlan::Track(remote)) => {
            muted(t!("dialogs.worktree.track", branch = typed, remote = remote).into())
                .into_any_element()
        }
        _ => div()
            .debug_selector(|| "worktree-start".into())
            .child(Select::new(&choice.start))
            .into_any_element(),
    };
    let fetch_note = match (source, branches) {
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
    v_flex()
        .gap_1()
        .child(div().text_sm().child(t!("dialogs.worktree.branch")))
        .child(Input::new(&choice.branch).w_full())
        .child(v_flex().children(rows))
        .child(div().pt_2().text_sm().child(t!("dialogs.worktree.start")))
        .child(start)
        .children(fetch_note)
        .into_any_element()
}

/// One row per linked worktree whose folder exists: its folder and branch, and whether a
/// Workspace shows it already.
fn render_worktree_list(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    parent_workspace_id: WorkspaceId,
    cx: &App,
) -> AnyElement {
    let Some(condr) = owner.upgrade() else {
        return div().into_any_element();
    };
    let condr = condr.read(cx);
    let theme = cx.theme();
    let muted = |text: SharedString| {
        div()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(text)
            .into_any_element()
    };
    let source = condr
        .branch_source
        .as_ref()
        .filter(|source| source.key == key && source.workspace_id == parent_workspace_id);
    let worktrees = match source.and_then(|source| source.listed.as_ref()) {
        None => return muted(t!("directory.loading").into()),
        Some(Err(error)) => return muted(error.clone().into()),
        Some(Ok(branches)) => &branches.worktrees,
    };
    if worktrees.is_empty() {
        return muted(t!("dialogs.worktree.none").into());
    }
    let session = condr
        .connection(key)
        .and_then(|connection| connection.session());
    let rows = worktrees.iter().map(|worktree| {
        let open = session
            .and_then(|session| session.workspace_by_root(&worktree.root))
            .map(|workspace| workspace.id());
        let root = worktree.root.clone();
        let owner = owner.clone();
        let id = format!("worktree-row-{}", root.display());
        h_flex()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .w_full()
            .min_h_9()
            .px_2()
            .gap_3()
            .rounded(theme.radius)
            .cursor_pointer()
            .hover(|row| row.bg(theme.list_hover))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .truncate()
                            .child(worktree.branch.clone().unwrap_or_else(|| "HEAD".into())),
                    )
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(root.display().to_string()),
                    ),
            )
            .when(open.is_some(), |row| {
                row.child(muted(t!("dialogs.worktree.open_already").into()))
            })
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                let root = root.clone();
                let _ = owner.update(cx, |this, cx| {
                    this.branch_source = None;
                    match open {
                        Some(workspace_id) => this.select_workspace(key, workspace_id, window, cx),
                        None => {
                            this.send_presenting_layout_to(
                                key,
                                LayoutCommand::OpenWorktree {
                                    parent_workspace_id,
                                    root_directory: root,
                                },
                                window,
                                cx,
                            );
                        }
                    }
                });
            })
    });
    v_flex()
        .debug_selector(|| "worktree-list".into())
        .gap_1()
        .children(rows)
        .into_any_element()
}

impl Condr {
    /// What the Server said of a worktree this Client asked for (ADR 0084): what its include
    /// file failed to copy, and, with `ask`, whether to run the commands its `condr.toml`
    /// declares; closing the question without Run skips them.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn worktree_ready(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        repository: PathBuf,
        setup: Option<String>,
        teardown: Option<String>,
        ask: bool,
        copy_failures: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        if !copy_failures.is_empty() {
            self.report_error(
                t!(
                    "dialogs.worktree.copy_failed",
                    failures = copy_failures.join("\n")
                ),
                cx,
            );
        }
        if !ask {
            return;
        }
        let name = repository.file_name().map_or_else(
            || repository.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let mut commands = Vec::new();
        commands.extend(setup.map(|setup| ("setup", setup)));
        commands.extend(teardown.map(|teardown| ("teardown", teardown)));
        let owner = cx.weak_entity();
        let handle = self.active_view().handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let answered = Rc::new(std::cell::Cell::new(false));
                window.open_alert_dialog(cx, move |alert, _, cx| {
                    let (answer_ok, answer_close) = (owner.clone(), owner.clone());
                    let (ok_answered, close_answered) = (answered.clone(), answered.clone());
                    let mono = cx.theme().mono_font_family.clone();
                    let description = v_flex()
                        .gap_2()
                        .child(t!(
                            "dialogs.worktree.run_question",
                            repository = name.clone()
                        ))
                        .children(commands.iter().map(|(kind, command)| {
                            h_flex()
                                .gap_3()
                                .items_start()
                                .child(div().w(rems(4.5)).flex_none().child(*kind))
                                .child(div().font_family(mono.clone()).child(command.clone()))
                        }))
                        .child(t!("dialogs.worktree.run_remembered"));
                    alert
                        .confirm()
                        .title(t!("dialogs.worktree.run_title"))
                        .description(description)
                        .ok_text(t!("dialogs.worktree.run"))
                        .cancel_text(t!("dialogs.worktree.skip_setup"))
                        .on_ok(move |_, _, cx| {
                            ok_answered.set(true);
                            let _ = answer_ok.update(cx, |this, _| {
                                this.answer_worktree_setup(key, workspace_id, true)
                            });
                            true
                        })
                        .on_close(move |_, _, cx| {
                            if !close_answered.replace(true) {
                                let _ = answer_close.update(cx, |this, _| {
                                    this.answer_worktree_setup(key, workspace_id, false)
                                });
                            }
                        })
                });
            });
        });
    }

    fn answer_worktree_setup(&mut self, key: ConnectionKey, workspace_id: WorkspaceId, run: bool) {
        let Some(connection) = self.connection(key) else {
            return;
        };
        let (Some(server_id), Some(session_id)) =
            (connection.model.server_id, connection.model.session_id)
        else {
            return;
        };
        connection.send(ClientMessage::WorktreeSetupAnswer {
            server_id,
            session_id,
            workspace_id,
            run,
        });
    }
}
