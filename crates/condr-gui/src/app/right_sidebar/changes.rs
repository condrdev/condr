//! The Changes view (ADR 0017): the presented Workspace's working-tree changes as the
//! Server reports them, against `HEAD` or the Base Branch (ADR 0034), each repository a
//! node of its own (ADR 0073). Everything shown here is Server data; the Client only asks
//! and draws.

use super::change_tree::{
    TreeRow, directory_row, file_row, repository_row, tree_actions, tree_directories, tree_rows,
};
use super::*;
use crate::widgets::dropdown::capped_dropdown;
use crate::widgets::git_marks::diff_stat;
use crate::widgets::list_row::{disclosure, row_highlight, row_menu};
use crate::widgets::placeholders::list_note;
use condr_core::protocol::DiffBase;
use condr_core::{
    GitChangeEntry, GitChangeStatus, GitChanges, GitDiffStat, MAX_GIT_CHANGES, absolute_path,
};
use std::borrow::Cow;

/// The three sections of the list, in display order, as Zed's git panel groups them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::app) enum ChangesSection {
    Conflicts,
    Tracked,
    Untracked,
}

impl ChangesSection {
    const ORDER: [Self; 3] = [Self::Conflicts, Self::Tracked, Self::Untracked];

    fn of(status: GitChangeStatus) -> Self {
        match status {
            GitChangeStatus::Conflicted => Self::Conflicts,
            GitChangeStatus::Untracked => Self::Untracked,
            GitChangeStatus::Added
            | GitChangeStatus::Modified
            | GitChangeStatus::Deleted
            | GitChangeStatus::Renamed => Self::Tracked,
        }
    }

    /// The section's header, with how many rows it holds.
    fn title(self, count: usize) -> Cow<'static, str> {
        match self {
            Self::Conflicts => t!("changes.section.conflicts", count = count),
            Self::Tracked => t!("changes.section.tracked", count = count),
            Self::Untracked => t!("changes.section.untracked", count = count),
        }
    }

    fn selector(self) -> &'static str {
        match self {
            Self::Conflicts => "changes-conflicts",
            Self::Tracked => "changes-tracked",
            Self::Untracked => "changes-untracked",
        }
    }
}

/// How this Client reads each Workspace's changes.
#[derive(Default)]
pub(in crate::app) struct ChangesState {
    pub(in crate::app) collapsed_sections: HashSet<ChangesSection>,
    /// Directories folded shut in the Changes tree, by connection, Workspace, section and
    /// Root-relative path; Workspace ids repeat across Servers, and a directory with both a
    /// tracked change and a new file is a row in two sections.
    pub(in crate::app) collapsed_dirs:
        HashSet<(ConnectionKey, WorkspaceId, ChangesSection, RelativePathBuf)>,
}

impl Condr {
    fn toggle_changes_section(&mut self, section: ChangesSection, cx: &mut Context<Self>) {
        if !self
            .right_sidebar
            .changes
            .collapsed_sections
            .remove(&section)
        {
            self.right_sidebar
                .changes
                .collapsed_sections
                .insert(section);
        }
        cx.notify();
    }

    /// What a Workspace's Changes and Diff Pane compare against (ADR 0034): the base when
    /// this Client chose it and the Server reports one, else `HEAD`.
    pub(in crate::app) fn diff_base(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        git: &WorkspaceGitSnapshot,
    ) -> DiffBase {
        if git
            .root_repository()
            .is_some_and(|repository| repository.base.is_some())
            && self
                .workspace_view(key, workspace_id)
                .is_some_and(|view| view.against_base)
        {
            DiffBase::MergeBase
        } else {
            DiffBase::Head
        }
    }

    /// What a Workspace's Changes and Diff Panes compare against, HEAD without Git.
    pub(in crate::app) fn workspace_diff_base(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
    ) -> DiffBase {
        self.connection(key)
            .and_then(|connection| connection.model.workspace_git().get(&workspace_id))
            .map_or(DiffBase::Head, |git| self.diff_base(key, workspace_id, git))
    }

    /// Switches what the Workspace's Changes compare against. The Diff Pane shows the other
    /// side from now on, so its answers are dropped and asked for again on the rebuild.
    pub(in crate::app) fn compare_changes_against(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        against: DiffBase,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(view) = self.workspace_view_mut(key, workspace_id) else {
            return;
        };
        let against_base = against == DiffBase::MergeBase;
        if view.against_base == against_base {
            return;
        }
        view.against_base = against_base;
        self.forget_workspace_diffs(key, workspace_id);
        self.schedule_state_save(cx);
        self.rebuild_dock(window, cx);
        cx.notify();
    }

    /// What the Changes list compares against (ADR 0034), named on a button whose menu
    /// offers `HEAD` and the base branch the Server names, the current one checked. Without
    /// a base there is nothing to choose, so the button names `HEAD` and is disabled.
    pub(in crate::app) fn render_changes_comparison(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        git: &WorkspaceGitSnapshot,
        against: DiffBase,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let button = Button::new("changes-comparison")
            .debug_selector(|| "changes-comparison".into())
            .ghost()
            .xsmall()
            .label(comparison_label(git, against));
        let base = git
            .root_repository()
            .and_then(|repository| repository.base.as_ref());
        let control = match base.map(|base| base.branch.clone()) {
            None => button
                .disabled(true)
                .tooltip(t!("changes.no_base"))
                .into_any_element(),
            Some(branch) => {
                let owner = cx.weak_entity();
                let menu = button
                    .dropdown_caret(true)
                    .dropdown_menu(move |menu, _, _| {
                        [
                            (DiffBase::Head, "HEAD".to_owned()),
                            (DiffBase::MergeBase, branch.clone()),
                        ]
                        .into_iter()
                        .fold(menu, |menu, (choice, label)| {
                            let owner = owner.clone();
                            menu.item(
                                PopupMenuItem::new(label)
                                    .checked(choice == against)
                                    .on_click(move |_, window, cx| {
                                        let _ = owner.update(cx, |this, cx| {
                                            this.compare_changes_against(
                                                key,
                                                workspace_id,
                                                choice,
                                                window,
                                                cx,
                                            );
                                        });
                                    }),
                            )
                        })
                    });
                capped_dropdown(menu).into_any_element()
            }
        };
        // How far the branch and its base have moved apart, so it is clear when to bring the
        // base in (ADR 0083); nothing while neither has moved.
        let divergence = base.and_then(|base| {
            let (ahead, behind) = (base.ahead, base.behind);
            let text = match (ahead, behind) {
                (0, 0) => return None,
                (_, 0) => t!("changes.divergence.ahead", ahead = ahead),
                (0, _) => t!("changes.divergence.behind", behind = behind),
                _ => t!("changes.divergence.both", ahead = ahead, behind = behind),
            };
            Some(
                div()
                    .debug_selector(|| "changes-divergence".into())
                    .flex_none()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(text),
            )
        });
        h_flex()
            .flex_none()
            .w_full()
            // The list's gutter: the hover box lines up with the rows', and the button's own
            // padding puts its label where the section chevrons start.
            .px_1()
            .py_1()
            .gap_1()
            .items_center()
            .child(control)
            .children(divergence)
            .into_any_element()
    }

    /// What a repository goes by in Changes and Git History: its directory under the Root, or
    /// the Workspace's name for the Root's own (ADR 0073).
    pub(in crate::app) fn repository_name(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        directory: &RelativePath,
    ) -> String {
        if !directory.as_str().is_empty() {
            return directory.to_string();
        }
        self.connection(key)
            .and_then(|connection| connection.session()?.workspace(workspace_id))
            .map(|workspace| workspace.name().to_owned())
            .unwrap_or_default()
    }

    /// The Changes view's body: the sections and their trees, each repository a node of its
    /// own when there are several or it lies under the Root (ADR 0073), or why there are
    /// none.
    pub(in crate::app) fn render_changes_list(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        git: &WorkspaceGitSnapshot,
        against: DiffBase,
        shown: Option<RelativePathBuf>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Copied out so the rows below can take `cx` again.
        let theme = cx.theme();
        let (radius, muted, warning) = (theme.radius, theme.muted_foreground, theme.warning);
        let entries: Vec<&GitChangeEntry> = shown_entries(git, against).collect();
        if entries.is_empty() {
            return empty_state(t!("changes.none"), cx);
        }
        let nodes: Vec<&RelativePath> = git
            .repositories
            .iter()
            .map(|repository| repository.directory.as_relative_path())
            .filter(|directory| !directory.as_str().is_empty() || git.repositories.len() > 1)
            .collect();
        let toolbar =
            self.render_changes_toolbar(key, workspace_id, &entries, &nodes, shown.as_deref(), cx);

        let mut list = v_flex().w_full().px_1().pb_1();
        if git
            .repositories
            .iter()
            .any(|repository| shown_changes(repository, against).truncated)
        {
            list = list.child(list_note(
                t!("changes.truncated", count = MAX_GIT_CHANGES),
                warning,
            ));
        }
        for section in ChangesSection::ORDER {
            let rows: Vec<&GitChangeEntry> = entries
                .iter()
                .copied()
                .filter(|entry| ChangesSection::of(entry.status) == section)
                .collect();
            if rows.is_empty() {
                continue;
            }
            let collapsed = self
                .right_sidebar
                .changes
                .collapsed_sections
                .contains(&section);
            let toggle_owner = cx.weak_entity();
            list = list.child(
                h_flex()
                    .id(section.selector())
                    .debug_selector(move || section.selector().into())
                    .h_7()
                    .w_full()
                    .px_1()
                    .gap_1()
                    .items_center()
                    .cursor_pointer()
                    .rounded(radius)
                    .map(|row| row_highlight(row, false, cx))
                    .on_click(move |_, _, cx| {
                        let _ = toggle_owner.update(cx, |this, cx| {
                            this.toggle_changes_section(section, cx);
                        });
                    })
                    .child(disclosure(!collapsed, cx))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(section.title(rows.len())),
                    ),
            );
            if collapsed {
                continue;
            }
            let folded = |path: &RelativePath| {
                self.right_sidebar.changes.collapsed_dirs.contains(&(
                    key,
                    workspace_id,
                    section,
                    path.to_relative_path_buf(),
                ))
            };
            for mut row in tree_rows(&rows, &nodes, folded) {
                let node = match &mut row {
                    TreeRow::Directory {
                        label,
                        path,
                        depth: 0,
                        ..
                    } => git
                        .repositories
                        .iter()
                        .find(|repository| repository.directory == *path)
                        .map(|repository| {
                            *label = self.repository_name(key, workspace_id, path);
                            let count = shown_changes(repository, against)
                                .entries
                                .iter()
                                .filter(|entry| ChangesSection::of(entry.status) == section)
                                .count();
                            (count, repository.branch.clone())
                        }),
                    _ => None,
                };
                list = list.child(self.render_change_row(
                    key,
                    workspace_id,
                    section,
                    row,
                    node,
                    shown.as_deref(),
                    cx,
                ));
            }
        }
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(toolbar)
            .child(
                sidebar_list("condr-changes-list", list)
                    .flex_1()
                    .min_h_0()
                    .w_full(),
            )
            .into_any_element()
    }

    /// The row above the Changes tree (ADR 0102): how many files the comparison shows and
    /// their summed `+N −N`, as a pull request sums its diff, then Locate in Files for the
    /// file the Diff Pane shows, Expand All and Collapse All. Collapse All folds every directory and repository
    /// node and leaves the sections open; Expand All opens them too.
    fn render_changes_toolbar(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        entries: &[&GitChangeEntry],
        nodes: &[&RelativePath],
        shown: Option<&RelativePath>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total = entries
            .iter()
            .filter_map(|entry| entry.stat)
            .reduce(|sum, stat| GitDiffStat {
                added: sum.added + stat.added,
                deleted: sum.deleted + stat.deleted,
            });
        let files = if entries.len() == 1 {
            t!("changes.repository_files.one", count = 1)
        } else {
            t!("changes.repository_files.other", count = entries.len())
        };
        let locate = self.locate_action(key, workspace_id, entries.iter().copied(), shown, cx);
        let directories: Vec<(ChangesSection, RelativePathBuf)> = ChangesSection::ORDER
            .into_iter()
            .flat_map(|section| {
                let rows: Vec<&GitChangeEntry> = entries
                    .iter()
                    .copied()
                    .filter(|entry| ChangesSection::of(entry.status) == section)
                    .collect();
                tree_directories(&rows, nodes)
                    .into_iter()
                    .map(move |path| (section, path))
            })
            .collect();
        let (expand_owner, collapse_owner) = (cx.weak_entity(), cx.weak_entity());
        let expand = move |_: &mut Window, cx: &mut App| {
            let _ = expand_owner.update(cx, |this, cx| {
                let changes = &mut this.right_sidebar.changes;
                changes
                    .collapsed_dirs
                    .retain(|(connection, id, _, _)| (*connection, *id) != (key, workspace_id));
                changes.collapsed_sections.clear();
                cx.notify();
            });
        };
        let collapse = move |_: &mut Window, cx: &mut App| {
            let _ = collapse_owner.update(cx, |this, cx| {
                this.right_sidebar.changes.collapsed_dirs.extend(
                    directories
                        .iter()
                        .map(|(section, path)| (key, workspace_id, *section, path.clone())),
                );
                cx.notify();
            });
        };
        h_flex()
            .debug_selector(|| "changes-toolbar".into())
            .flex_none()
            .w_full()
            .h_7()
            .px_2()
            .gap_2()
            .justify_between()
            .items_center()
            .child(
                h_flex()
                    .min_w_0()
                    .gap_2()
                    .text_xs()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(files),
                    )
                    .children(total.map(|total| diff_stat(total, cx))),
            )
            .child(tree_actions("changes", locate, expand, collapse))
            .into_any_element()
    }

    /// A Changes row: a directory folds, a file opens in the Diff Pane and has the file menu.
    /// `node` is a repository's file count and branch when the directory is its node.
    #[allow(clippy::too_many_arguments)]
    fn render_change_row(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        section: ChangesSection,
        row: TreeRow<'_>,
        node: Option<(usize, Option<String>)>,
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
            } => {
                // The section is part of the id: the same directory in two sections is two
                // rows, and rows sharing an id would share one click state.
                let id = format!("{}-dir-{path}", section.selector());
                match node {
                    Some((count, branch)) => {
                        repository_row(id, label, folded, count, branch.as_deref(), cx)
                    }
                    None => directory_row(id, label, depth, folded, cx),
                }
                .on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        let dir = (key, workspace_id, section, path.clone());
                        if !this.right_sidebar.changes.collapsed_dirs.remove(&dir) {
                            this.right_sidebar.changes.collapsed_dirs.insert(dir);
                        }
                        cx.notify();
                    });
                })
                .into_any_element()
            }
            TreeRow::File { name, entry, depth } => {
                let selected = shown == Some(entry.path.as_relative_path());
                let deleted = entry.status == GitChangeStatus::Deleted;
                let path = entry.path.clone();
                // A deleted file has no path a Pane could use.
                let absolute = self
                    .connection(key)
                    .and_then(|connection| connection.session())
                    .and_then(|session| session.workspace(workspace_id))
                    .filter(|_| !deleted)
                    .map(|workspace| absolute_path(workspace.root_directory(), &entry.path));
                let drag_name = name.clone();
                file_row(
                    format!("change-{}", entry.path),
                    name,
                    entry,
                    depth,
                    selected,
                    cx,
                )
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        this.show_diff_on(key, workspace_id, path.clone(), window, cx);
                    });
                })
                .map(|row| pane_drop::draggable_entry(row, key, absolute, &drag_name, false))
                .map(|row| {
                    let menu =
                        self.file_context_menu(key, workspace_id, &entry.path, Some(!deleted), cx);
                    row_menu(row, selected, menu, cx)
                })
                .into_any_element()
            }
        }
    }
}

/// The change list a comparison shows of a repository; `HEAD`'s when the Server reports no
/// base.
pub(in crate::app) fn shown_changes(
    repository: &RepositoryGitSnapshot,
    against: DiffBase,
) -> &GitChanges {
    match (against, &repository.base) {
        (DiffBase::MergeBase, Some(base)) => &base.changes,
        _ => &repository.changes,
    }
}

/// What a comparison shows of every repository of the Workspace, in their order.
pub(in crate::app) fn shown_entries(
    git: &WorkspaceGitSnapshot,
    against: DiffBase,
) -> impl Iterator<Item = &GitChangeEntry> {
    git.repositories
        .iter()
        .flat_map(move |repository| &shown_changes(repository, against).entries)
}

/// What the Changes header and the Diff Pane header say a comparison is against; only the
/// repository the Root is in has a base.
pub(in crate::app) fn comparison_label(
    git: &WorkspaceGitSnapshot,
    against: DiffBase,
) -> Cow<'static, str> {
    let base = git
        .root_repository()
        .and_then(|repository| repository.base.as_ref());
    match (against, base) {
        (DiffBase::MergeBase, Some(base)) => t!("changes.comparison.base", branch = base.branch),
        _ => t!("changes.comparison.head"),
    }
}

#[cfg(test)]
mod tests {
    use super::ChangesSection;
    use condr_core::GitChangeStatus;
    #[test]
    fn statuses_land_in_zed_sections() {
        assert_eq!(
            ChangesSection::of(GitChangeStatus::Conflicted),
            ChangesSection::Conflicts
        );
        assert_eq!(
            ChangesSection::of(GitChangeStatus::Untracked),
            ChangesSection::Untracked
        );
        for status in [
            GitChangeStatus::Added,
            GitChangeStatus::Modified,
            GitChangeStatus::Deleted,
            GitChangeStatus::Renamed,
        ] {
            assert_eq!(ChangesSection::of(status), ChangesSection::Tracked);
        }
    }
}
