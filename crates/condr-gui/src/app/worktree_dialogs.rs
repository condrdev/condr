//! The repository's branches and worktrees as its Server lists them (ADR 0083), for New
//! Worktree's From (ADR 0087) and Open Existing Worktree. The listing comes at once and
//! again after the Server's `git fetch`, which replaces it.

use super::*;
use condr_core::GitBranches;
use condr_core::protocol::{GitBranchesRequest, GitRequest};
use rust_i18n::t;

/// What the open worktree dialog or Task form lists; the next one replaces it.
#[derive(Clone)]
pub(super) struct BranchSource {
    key: ConnectionKey,
    workspace_id: WorkspaceId,
    /// The listing asked for without a fetch, and the one after it while it runs.
    quick: u64,
    pub(super) fetching: Option<u64>,
    pub(super) listed: Option<Result<GitBranches, String>>,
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
            this.connection_mut(key)?
                .outbox
                .call(GitRequest::GetGitBranches(GitBranchesRequest {
                    workspace_id,
                    fetch,
                    start: None,
                }))
        };
        let quick = ask(self, false).unwrap_or_default();
        let fetching = fetch.then(|| ask(self, true)).flatten();
        self.branch_source = Some(BranchSource {
            key,
            workspace_id,
            quick,
            fetching,
            listed: None,
        });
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
        let workspace_id = source.workspace_id;
        let landed = result.as_ref().ok().cloned();
        source.listed = Some(result);
        if let Some(branches) = landed {
            self.new_worktree_branches_landed(key, workspace_id, branches, cx);
        }
        true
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
            window.open_modal(cx, move |dialog, _, _| {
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
                            )
                            .takes_enter(),
                    )
            });
        });
    }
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
                    .child(div().text_sm().truncate().child(
                        worktree.branch.clone().unwrap_or_else(|| {
                            // No branch: as the sidebar says a detached HEAD.
                            t!("sidebar.detached").into_owned()
                        }),
                    ))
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
                        None => this.open_worktree_on(key, parent_workspace_id, root, window, cx),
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
    /// A worktree that is there already, as a Workspace.
    pub(super) fn open_worktree_on(
        &mut self,
        key: ConnectionKey,
        parent_workspace_id: WorkspaceId,
        root_directory: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = LayoutCommand::OpenWorktree {
            parent_workspace_id,
            root_directory,
        };
        if let Some(request) = self.send_presenting_layout_to(key, command, window, cx) {
            self.new_workspace_asked(key, request);
        }
    }

    /// What the Server said of a worktree this Client asked for (ADR 0084): what its include
    /// file failed to copy.
    pub(super) fn worktree_ready(&mut self, copy_failures: Vec<String>, cx: &mut Context<Self>) {
        if !copy_failures.is_empty() {
            self.report_error(
                t!(
                    "dialogs.worktree.copy_failed",
                    failures = copy_failures.join("\n")
                ),
                cx,
            );
        }
    }
}
