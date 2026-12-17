//! Git History (ADR 0046): the presented Workspace's commits, newest first, and below them
//! the files a selected one changed; clicking one shows it in the Workspace's Diff Pane. It
//! reads only; nothing here acts on the repository.

use super::change_tree::{
    TreeRow, directory_row, file_row, tree_actions, tree_directories, tree_rows,
};
use super::*;
use crate::app::left_sidebar::{upstream_counts, upstream_label};
use crate::widgets::dropdown::capped_dropdown;
use crate::widgets::format::age;
use crate::widgets::git_marks::short_id;
use crate::widgets::list_row::{row_highlight, row_menu};
use crate::widgets::placeholders::{empty_state, failed_state, list_note};
use condr_core::{GitChangeEntry, GitChangeStatus, MAX_GIT_CHANGES};
use gpui_kit::component::resizable::{resizable_panel, v_resizable};

/// Which commit Git History opens, in which repository, and its folds.
#[derive(Default)]
pub(in crate::app) struct GitHistoryState {
    /// The commit each Workspace's Git History lists the files of, below its commits.
    pub(in crate::app) selected_commits: HashMap<(ConnectionKey, WorkspaceId), String>,
    /// The repository each Workspace above several shows in Git History (ADR 0073); this
    /// Client's view, never remembered.
    pub(in crate::app) repositories: HashMap<(ConnectionKey, WorkspaceId), RelativePathBuf>,
    /// Directories folded shut in those files' tree, whichever commit is selected.
    pub(in crate::app) collapsed_dirs: HashSet<(ConnectionKey, WorkspaceId, RelativePathBuf)>,
}

/// The branch a repository is on, or that its `HEAD` is detached.
fn repository_branch(repository: &RepositoryGitSnapshot) -> String {
    repository
        .branch
        .clone()
        .unwrap_or_else(|| t!("git_history.detached").into_owned())
}

impl Condr {
    /// Git History's first row, level with Changes' comparison row: the branch the commits are
    /// on and `↑N ↓N` against its upstream, as the Workspace's row in the left sidebar shows.
    /// With several repositories the branch is a menu of them (ADR 0073).
    pub(in crate::app) fn render_git_history_head(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        git: &WorkspaceGitSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(shown) = self.git_history_repository(key, workspace_id, git) else {
            return div().into_any_element();
        };
        let menu =
            self.git_history_repository_menu("git-history-repository", key, workspace_id, git, cx);
        let control = menu.unwrap_or_else(|| {
            // `px_1`, `h_5` and the colour are an xsmall ghost Button's, so the name reads
            // like "Against HEAD" and sits where it does. Without a base that Button is
            // disabled, and Kit dims a disabled one's label so.
            div()
                .h_5()
                .px_1()
                .flex()
                .items_center()
                .min_w_0()
                .truncate()
                .text_color(if shown.base.is_some() {
                    cx.theme().secondary_foreground
                } else {
                    cx.theme().muted_foreground.opacity(0.5)
                })
                .child(repository_branch(shown))
                .into_any_element()
        });
        h_flex()
            .flex_none()
            .w_full()
            .px_1()
            .py_1()
            .gap_2()
            .justify_between()
            .items_center()
            .text_xs()
            .child(control)
            .children(shown.upstream.and_then(upstream_counts).map(|counts| {
                div()
                    .debug_selector(|| "git-history-upstream".into())
                    .flex_none()
                    .pr_2()
                    .child(upstream_label(&counts, cx))
            }))
            .into_any_element()
    }

    /// The menu of a Workspace's repositories that Git History and Git Graph show one of
    /// (ADR 0073), saying Repository so it is not taken for a branch (ADR 0079); none for a
    /// Workspace in one repository.
    pub(in crate::app) fn git_history_repository_menu(
        &self,
        id: &'static str,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        git: &WorkspaceGitSnapshot,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if git.repositories.len() == 1 && git.root_repository().is_some() {
            return None;
        }
        let shown = self.git_history_repository(key, workspace_id, git)?;
        let label = |repository: &RepositoryGitSnapshot| {
            let name = self.repository_name(key, workspace_id, &repository.directory);
            name.to_string()
        };
        let choices: Vec<(RelativePathBuf, String)> = git
            .repositories
            .iter()
            .map(|repository| (repository.directory.clone(), label(repository)))
            .collect();
        let current = shown.directory.clone();
        let owner = cx.weak_entity();
        let menu = Button::new(id)
            .debug_selector(move || id.into())
            .ghost()
            .xsmall()
            .label(t!("git_history.repository_menu", name = label(shown)))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                choices.iter().fold(menu, |menu, (directory, label)| {
                    let owner = owner.clone();
                    let directory = directory.clone();
                    menu.item(
                        PopupMenuItem::new(label.clone())
                            .checked(directory == current)
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.choose_git_history_repository(
                                        key,
                                        workspace_id,
                                        directory.clone(),
                                        cx,
                                    );
                                });
                            }),
                    )
                })
            });
        Some(capped_dropdown(menu).into_any_element())
    }

    /// The repository Git History shows: this Client's pick for the Workspace, which it does
    /// not save, else the first (ADR 0073).
    pub(in crate::app) fn git_history_repository<'a>(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        git: &'a WorkspaceGitSnapshot,
    ) -> Option<&'a RepositoryGitSnapshot> {
        self.right_sidebar
            .git_history
            .repositories
            .get(&(key, workspace_id))
            .and_then(|chosen| {
                git.repositories
                    .iter()
                    .find(|repository| repository.directory == *chosen)
            })
            .or_else(|| git.repositories.first())
    }

    /// The directory of the repository Git History shows, empty for the Root's own.
    pub(in crate::app) fn git_history_directory(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
    ) -> RelativePathBuf {
        self.connection(key)
            .and_then(|connection| connection.model.workspace_git().get(&workspace_id))
            .and_then(|git| self.git_history_repository(key, workspace_id, git))
            .map(|repository| repository.directory.clone())
            .unwrap_or_default()
    }

    /// Shows another repository's Git History: what was loaded of the last one goes, and the
    /// rebuild asks for the first page.
    pub(in crate::app) fn choose_git_history_repository(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        directory: RelativePathBuf,
        cx: &mut Context<Self>,
    ) {
        if self.git_history_directory(key, workspace_id) == directory {
            return;
        }
        self.right_sidebar
            .git_history
            .repositories
            .insert((key, workspace_id), directory);
        self.right_sidebar
            .git_history
            .selected_commits
            .remove(&(key, workspace_id));
        if let Some(connection) = self.connection_mut(key) {
            connection.git_log.history.forget(workspace_id);
        }
        self.forget_git_graph(key, workspace_id, cx);
        cx.notify();
    }

    /// Git History's body: the commits loaded so far, newest first, and "Show more" while the
    /// Server says there are more; below them, while one is selected, the files it changed.
    pub(in crate::app) fn render_git_history(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        shown_diff: Option<&RelativePath>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(connection) = self.connection(key) else {
            return empty_state(t!("git_history.no_workspace"), cx);
        };
        let history = &connection.git_log.history;
        let Some(log) = history.log(workspace_id) else {
            if !history.is_pending(workspace_id) {
                let owner = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = owner.update(cx, |this, cx| {
                        // Two renders before this runs ask once.
                        if this.connection(key).is_some_and(|connection| {
                            !connection.git_log.history.is_pending(workspace_id)
                        }) {
                            this.request_log(key, workspace_id, false);
                        }
                        cx.notify();
                    });
                });
            }
            return empty_state(t!("git_history.loading"), cx);
        };
        // ponytail: a failed page shows as the end of Git History; the next refresh asks again.
        let Ok(log) = log else {
            return empty_state(t!("git_history.no_commits"), cx);
        };
        if log.commits.is_empty() {
            return empty_state(t!("git_history.no_commits"), cx);
        }
        let shown = self
            .diff_pane
            .commits
            .get(&(key, workspace_id))
            .filter(|chosen| shown_diff == Some(chosen.path.as_relative_path()))
            .map(|chosen| (chosen.commit.id.as_str(), chosen.path.as_relative_path()));
        let selected = self
            .right_sidebar
            .git_history
            .selected_commits
            .get(&(key, workspace_id))
            .and_then(|id| log.commits.iter().find(|commit| commit.id == *id));
        let mut list = v_flex().w_full().px_1().py_1();
        for commit in &log.commits {
            let is_selected = selected.is_some_and(|selected| selected.id == commit.id);
            list = list.child(self.render_commit_row(key, workspace_id, commit, is_selected, cx));
        }
        if log.more {
            let loading = history.is_pending(workspace_id);
            let owner = cx.weak_entity();
            list = list.child(
                div().px_2().py_1().child(
                    Button::new("git-history-more")
                        .debug_selector(|| "git-history-more".into())
                        .ghost()
                        .xsmall()
                        .label(t!("git_history.show_more"))
                        .loading(loading)
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.request_log(key, workspace_id, true);
                                cx.notify();
                            });
                        }),
                ),
            );
        }
        let list = sidebar_list("condr-git-history-list", list).size_full();
        let body = div().flex_1().min_h_0().w_full();
        match selected {
            Some(commit) => body.child(
                v_resizable("condr-git-history")
                    .child(resizable_panel().child(list))
                    .child(
                        resizable_panel().child(
                            self.render_commit_files(
                                key,
                                workspace_id,
                                commit,
                                shown
                                    .filter(|(id, _)| *id == commit.id)
                                    .map(|(_, path)| path),
                                cx,
                            ),
                        ),
                    ),
            ),
            None => body.child(list),
        }
        .into_any_element()
    }

    /// Two lines: the subject, then the short id, the author and the age. A click selects
    /// the commit, and another on it lets go; its menu copies the id or the subject.
    fn render_commit_row(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        commit: &CommitSummary,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let selector: SharedString = format!("commit-{}", short_id(&commit.id)).into();
        let owner = cx.weak_entity();
        let id = commit.id.clone();
        let copy_id = commit.id.clone();
        let subject = commit.subject.clone();
        h_flex()
            .id(selector.clone())
            .debug_selector(move || selector.to_string())
            .w_full()
            .min_w_0()
            .px_2()
            .py_1()
            .cursor_pointer()
            .rounded(theme.radius)
            .map(|row| row_highlight(row, selected, cx))
            .on_click(move |_, _, cx| {
                let _ = owner.update(cx, |this, cx| {
                    let selected = &mut this.right_sidebar.git_history.selected_commits;
                    if selected.get(&(key, workspace_id)) == Some(&id) {
                        selected.remove(&(key, workspace_id));
                    } else {
                        selected.insert((key, workspace_id), id.clone());
                    }
                    cx.notify();
                });
            })
            .map(|row| {
                let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
                    let (copy_id, subject) = (copy_id.clone(), subject.clone());
                    menu.item(
                        PopupMenuItem::new(t!("git_history.copy_commit_id"))
                            .icon(menu_icon(Glyph::Copy))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy_id.clone()));
                            }),
                    )
                    .item(
                        PopupMenuItem::new(t!("git_history.copy_subject"))
                            .icon(menu_icon(Glyph::Copy))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(subject.clone()));
                            }),
                    )
                };
                row_menu(row, selected, menu, cx)
            })
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(div().text_sm().truncate().child(commit.subject.clone()))
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{} · {} · {}",
                                short_id(&commit.id),
                                commit.author,
                                age(commit.time)
                            )),
                    ),
            )
            .into_any_element()
    }

    /// The files the selected commit changed, as Changes draws its tree, under a count and
    /// the tree's Locate in Files, Expand All and Collapse All (ADR 0102).
    fn render_commit_files(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        commit: &CommitSummary,
        shown: Option<&RelativePath>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (muted, warning) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.warning)
        };
        let slot = (workspace_id, commit.id.clone());
        let Some(connection) = self.connection(key) else {
            return empty_state(t!("git_history.no_workspace"), cx);
        };
        let details = match connection.git_log.commit(&slot) {
            None => {
                // Asked here rather than on the click, so a reconnect that dropped the
                // answer asks again.
                if !connection.git_log.commit_pending(&slot) {
                    let owner = cx.weak_entity();
                    let id = commit.id.clone();
                    cx.defer(move |cx| {
                        let _ = owner.update(cx, |this, cx| {
                            let repository = this.git_history_directory(key, workspace_id);
                            this.request_commit(key, workspace_id, repository, id);
                            cx.notify();
                        });
                    });
                }
                return empty_state(t!("git_history.loading_commit"), cx);
            }
            Some(Err(error)) => return failed_state(error.clone(), cx),
            Some(Ok(details)) => details,
        };
        let mut list = v_flex().w_full().px_1().pb_1();
        if details.changes.truncated {
            list = list.child(list_note(
                t!("git_history.truncated", limit = MAX_GIT_CHANGES),
                warning,
            ));
        }
        if details.changes.entries.is_empty() {
            list = list.child(list_note(t!("git_history.no_file_changes"), muted));
        }
        let entries: Vec<&GitChangeEntry> = details.changes.entries.iter().collect();
        let folded = |path: &RelativePath| {
            self.right_sidebar.git_history.collapsed_dirs.contains(&(
                key,
                workspace_id,
                path.to_relative_path_buf(),
            ))
        };
        for row in tree_rows(&entries, &[], folded) {
            list =
                list.child(self.render_commit_file_row(key, workspace_id, commit, row, shown, cx));
        }
        // Locate in Files finds the file the Diff Pane shows.
        let locate = self.locate_action(key, workspace_id, entries.iter().copied(), shown, cx);
        let directories = tree_directories(&entries, &[]);
        let (expand_owner, collapse_owner) = (cx.weak_entity(), cx.weak_entity());
        let expand = move |_: &mut Window, cx: &mut App| {
            let _ = expand_owner.update(cx, |this, cx| {
                this.right_sidebar
                    .git_history
                    .collapsed_dirs
                    .retain(|(connection, id, _)| (*connection, *id) != (key, workspace_id));
                cx.notify();
            });
        };
        let collapse = move |_: &mut Window, cx: &mut App| {
            let _ = collapse_owner.update(cx, |this, cx| {
                this.right_sidebar.git_history.collapsed_dirs.extend(
                    directories
                        .iter()
                        .map(|path| (key, workspace_id, path.clone())),
                );
                cx.notify();
            });
        };
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .h_7()
                    .px_2()
                    .gap_2()
                    .items_center()
                    .text_xs()
                    .text_color(muted)
                    .child(div().flex_1().min_w_0().truncate().child(t!(
                        "git_history.changed_files",
                        count = details.changes.entries.len()
                    )))
                    .child(tree_actions("git-history", locate, expand, collapse)),
            )
            .child(
                sidebar_list("condr-commit-files", list)
                    .flex_1()
                    .min_h_0()
                    .w_full(),
            )
            .into_any_element()
    }

    /// A row of a commit's files: a directory folds, a file shows in the Diff Pane as the
    /// commit changed it and has `commit_file_menu`.
    fn render_commit_file_row(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        commit: &CommitSummary,
        row: TreeRow<'_>,
        shown: Option<&RelativePath>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        match row {
            TreeRow::Directory {
                label,
                path,
                depth,
                folded,
            } => directory_row(format!("commit-files-dir-{path}"), label, depth, folded, cx)
                .on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        let dir = (key, workspace_id, path.clone());
                        if !this.right_sidebar.git_history.collapsed_dirs.remove(&dir) {
                            this.right_sidebar.git_history.collapsed_dirs.insert(dir);
                        }
                        cx.notify();
                    });
                })
                .into_any_element(),
            TreeRow::File { name, entry, depth } => {
                let id = format!("commit-file-{}-{}", short_id(&commit.id), entry.path);
                let selected = shown == Some(entry.path.as_relative_path());
                let menu =
                    self.commit_file_menu(key, workspace_id, Some(commit.clone()), entry, cx);
                let commit = commit.clone();
                let path = entry.path.clone();
                let row = file_row(id, name, entry, depth, selected, cx).on_click(
                    move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.show_commit_diff(
                                key,
                                workspace_id,
                                commit.clone(),
                                path.clone(),
                                window,
                                cx,
                            );
                        });
                    },
                );
                row_menu(row, selected, menu, cx).into_any_element()
            }
        }
    }

    /// The right-click menu of a file a commit changed, in Git History and Git Graph alike:
    /// its diff as the commit changed it, the file as it is now and where it is in Files,
    /// which one the commit deleted lacks (ADR 0046, ADR 0102), and its paths.
    pub(in crate::app) fn commit_file_menu(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        commit: Option<CommitSummary>,
        entry: &GitChangeEntry,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let owner = cx.weak_entity();
        let path = entry.path.clone();
        let deleted = entry.status == GitChangeStatus::Deleted;
        let (absolute, _) = self.entry_locations(key, workspace_id, &path);
        move |menu, _, _| {
            let (diff_owner, file_owner, locate_owner) =
                (owner.clone(), owner.clone(), owner.clone());
            let (diff_path, file_path, commit) = (path.clone(), path.clone(), commit.clone());
            let locate_path = path.clone();
            let menu = menu
                .item(
                    PopupMenuItem::new(t!("git_history.show_diff"))
                        .icon(menu_icon(Glyph::FileDiff))
                        .disabled(commit.is_none())
                        .on_click(move |_, window, cx| {
                            let Some(commit) = commit.clone() else {
                                return;
                            };
                            let _ = diff_owner.update(cx, |this, cx| {
                                let path = diff_path.clone();
                                this.show_commit_diff(key, workspace_id, commit, path, window, cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(t!("files.menu.show_file"))
                        .icon(menu_icon(Glyph::FileText))
                        .disabled(deleted)
                        .on_click(move |_, window, cx| {
                            let _ = file_owner.update(cx, |this, cx| {
                                this.show_file_on(key, workspace_id, file_path.clone(), window, cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(t!("files.menu.locate"))
                        .icon(menu_icon(Glyph::Locate))
                        .disabled(deleted)
                        .on_click(move |_, _, cx| {
                            let _ = locate_owner.update(cx, |this, cx| {
                                this.locate_in_files(key, workspace_id, locate_path.clone(), cx);
                            });
                        }),
                )
                .separator();
            path_copy_items(menu, path.to_string(), absolute.clone())
        }
    }

    /// Shows `path` as `commit` changed it in the Workspace's Diff Pane: the ordinary
    /// `ShowDiff`, with the commit as this Client's own choice (ADR 0046).
    pub(in crate::app) fn show_commit_diff(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        commit: CommitSummary,
        path: RelativePathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_diff_on(key, workspace_id, path.clone(), window, cx);
        self.diff_pane
            .commits
            .insert((key, workspace_id), DiffCommit { path, commit });
        // A Tab already on this path gets no layout change to resync it.
        self.rebuild_dock(window, cx);
        cx.notify();
    }

    /// Asks for Git History's first page, which replaces what is shown once it lands, or with
    /// `more` the next, which walks on from where the first began.
    pub(in crate::app) fn request_log(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        more: bool,
    ) {
        let repository = self.git_history_directory(key, workspace_id);
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        connection.git_log.history.request(
            &mut connection.outbox,
            workspace_id,
            workspace_id,
            more,
            condr_core::LogStart::Head,
            condr_core::LogFilter::default(),
            repository,
        );
    }

    /// Git History's first page again, once `HEAD` moved or the user refreshed; only for a
    /// Workspace whose Git History was loaded, and the old list stays until the new one lands.
    pub(in crate::app) fn reload_git_history(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
    ) {
        if self
            .connection(key)
            .is_none_or(|connection| connection.git_log.history.log(workspace_id).is_none())
        {
            return;
        }
        // A newer first page wins over a later page in flight.
        self.request_log(key, workspace_id, false);
    }

    pub(in crate::app) fn request_commit(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        repository: RelativePathBuf,
        commit: String,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let slot = (workspace_id, commit);
        if connection.git_log.commit_wanted(&slot) {
            connection
                .git_log
                .request_commit(&mut connection.outbox, slot, repository);
        }
    }
}
