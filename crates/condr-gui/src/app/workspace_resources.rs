//! Server answers and their current requests share one lifecycle per connection.
use super::*;
use condr_core::OldFile;
use condr_core::protocol::{DiffBase, RepositorySettings};

type ResourcePath = (WorkspaceId, RelativePathBuf);

/// Answers from the Server by key, and the request each key still waits on: only the
/// latest request's answer lands, so a late answer to an older one is dropped.
pub(super) struct Fetched<K, V> {
    answers: HashMap<K, V>,
    pending: HashMap<K, u64>,
}

impl<K, V> Default for Fetched<K, V> {
    fn default() -> Self {
        Self {
            answers: HashMap::new(),
            pending: HashMap::new(),
        }
    }
}

impl<K: Eq + std::hash::Hash, V> Fetched<K, V> {
    pub(super) fn get(&self, key: &K) -> Option<&V> {
        self.answers.get(key)
    }

    pub(super) fn is_pending(&self, key: &K) -> bool {
        self.pending.contains_key(key)
    }

    /// Neither answered nor asked for, so it is still to be asked.
    pub(super) fn wants(&self, key: &K) -> bool {
        !self.answers.contains_key(key) && !self.pending.contains_key(key)
    }

    pub(super) fn asked(&mut self, key: K, request_id: u64) {
        self.pending.insert(key, request_id);
    }

    /// Whether `request_id` is what `key` waits on; it then waits no more.
    fn settle(&mut self, key: &K, request_id: u64) -> bool {
        if self.pending.get(key) != Some(&request_id) {
            return false;
        }
        self.pending.remove(key);
        true
    }

    /// Takes `answer` as `key`'s, whatever it waited on.
    pub(super) fn replace(&mut self, key: K, answer: V) {
        self.pending.remove(&key);
        self.answers.insert(key, answer);
    }

    /// Keeps `answer` when it answers the request `key` waits on.
    pub(super) fn land(&mut self, key: K, request_id: u64, answer: V) -> bool {
        if !self.settle(&key, request_id) {
            return false;
        }
        self.answers.insert(key, answer);
        true
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &K> {
        self.answers.keys()
    }

    #[cfg(test)]
    pub(super) fn pending_keys(&self) -> impl Iterator<Item = &K> {
        self.pending.keys()
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.answers.is_empty()
    }

    pub(super) fn retain(&mut self, keep: impl Fn(&K) -> bool) {
        self.answers.retain(|key, _| keep(key));
        self.pending.retain(|key, _| keep(key));
    }

    fn clear_pending(&mut self) {
        self.pending.clear();
    }

    fn clear(&mut self) {
        self.answers.clear();
        self.pending.clear();
    }
}

#[derive(Default)]
pub(super) struct WorkspaceResources {
    pub(super) diffs: Fetched<ResourcePath, Result<FileDiff, String>>,
    pub(super) diffs_generation: u64,
    pub(super) directories: Fetched<ResourcePath, Result<DirectoryListing, String>>,
    /// An unchanged answer keeps its generation and therefore its Editor and viewport.
    pub(super) files: Fetched<ResourcePath, (u64, Result<FileContent, String>)>,
    pub(super) files_generation: u64,
    /// Each Workspace's Git History as far as it was loaded (ADR 0046).
    pub(super) logs: HashMap<WorkspaceId, GitLog>,
    /// The page each Workspace waits for: its request and how many commits it skips.
    pub(super) pending_logs: HashMap<WorkspaceId, (u64, u32)>,
    /// Each Git Graph Pane's log as far as it was loaded (ADR 0079), or why its first page
    /// failed.
    pub(super) graph_logs: HashMap<PaneId, Result<GitLog, String>>,
    /// The page each Git Graph Pane waits for: its request and how many commits it skips.
    pub(super) pending_graph_logs: HashMap<PaneId, (u64, u32)>,
    /// Moves on with every page that lands, so a table knows to take its rows again.
    pub(super) graph_generation: u64,
    /// What Repository Settings shows for the repository each Workspace follows (ADR 0086).
    pub(super) repository_settings: Fetched<WorkspaceId, Result<RepositorySettings, String>>,
    /// Repository Settings saves on their way, by request, for the Workspace each names.
    pub(super) repository_saves: HashMap<u64, WorkspaceId>,
    /// The branches that reach a commit, which Git Graph's details list (ADR 0079).
    pub(super) commit_branches: Fetched<(WorkspaceId, String), Result<Vec<String>, String>>,
    /// Unfolded commits; a commit never changes, so only a reset drops them.
    pub(super) commits: Fetched<(WorkspaceId, String), Result<CommitDetails, String>>,
    /// One file of one commit, as its Diff Pane shows it.
    pub(super) commit_diffs: HashMap<CommitPath, Result<FileDiff, String>>,
    /// The `GitDiff` requests for them; the reply names only the path.
    pub(super) pending_commit_diffs: HashMap<u64, CommitPath>,
    /// The side each Preview Pane's file is compared with for its change marks (ADR 0050),
    /// with the generation it landed at; `None` marks nothing.
    pub(super) old_files: Fetched<OldFilePath, (u64, Option<Arc<str>>)>,
    pub(super) old_files_generation: u64,
    /// `GitOldFile` requests sent and not answered, dropped ones included: an older Server
    /// answers each with a bare `Error` that names no request.
    old_files_in_flight: u32,
    /// The Server refused `GitOldFile`, so it is older; asked no more until a Bootstrap.
    pub(super) old_files_unsupported: bool,
    #[cfg(test)]
    pub(super) old_file_requests: u32,
}

/// A Workspace, a path in it and what that path is compared with.
pub(super) type OldFilePath = (WorkspaceId, RelativePathBuf, DiffBase);

/// A Workspace, a commit id and a path in that commit.
pub(super) type CommitPath = (WorkspaceId, String, RelativePathBuf);

impl WorkspaceResources {
    pub(super) fn clear_pending(&mut self) {
        self.diffs.clear_pending();
        self.directories.clear_pending();
        self.files.clear_pending();
        self.pending_logs.clear();
        self.pending_graph_logs.clear();
        self.commit_branches.clear_pending();
        self.repository_settings.clear_pending();
        self.repository_saves.clear();
        self.commits.clear_pending();
        self.pending_commit_diffs.clear();
        self.old_files.clear_pending();
    }

    /// The transport closed or was replaced: nothing sent on it is answered any more. A
    /// recovery Bootstrap keeps it, so only this forgets the requests in flight.
    pub(super) fn connection_closed(&mut self) {
        self.old_files_in_flight = 0;
    }

    pub(super) fn reset(&mut self) {
        self.clear_pending();
        self.diffs.clear();
        self.diffs_generation += 1;
        self.directories.clear();
        self.files.clear();
        self.files_generation += 1;
        self.logs.clear();
        self.graph_logs.clear();
        self.graph_generation += 1;
        self.commit_branches.clear();
        self.repository_settings.clear();
        self.commits.clear();
        self.commit_diffs.clear();
        self.old_files.clear();
        self.old_files_unsupported = false;
    }

    pub(super) fn retain_workspaces(&mut self, live: &HashSet<WorkspaceId>) {
        self.diffs.retain(|(id, _)| live.contains(id));
        self.directories.retain(|(id, _)| live.contains(id));
        self.files.retain(|(id, _)| live.contains(id));
        self.logs.retain(|id, _| live.contains(id));
        self.pending_logs.retain(|id, _| live.contains(id));
        self.commits.retain(|(id, _)| live.contains(id));
        self.commit_branches.retain(|(id, _)| live.contains(id));
        self.repository_settings.retain(|id| live.contains(id));
        self.commit_diffs.retain(|(id, _, _), _| live.contains(id));
        self.pending_commit_diffs
            .retain(|_, (id, _, _)| live.contains(id));
        self.old_files.retain(|(id, _, _)| live.contains(id));
    }

    /// The Workspace's Git state or comparison moved: diffs and old sides are asked for
    /// again. A Preview Pane keeps its marks until the new side lands.
    pub(super) fn invalidate_diffs(&mut self, workspace_id: WorkspaceId) {
        self.diffs.retain(|(id, _)| *id != workspace_id);
        self.diffs_generation += 1;
        self.old_files.retain(|(id, _, _)| *id != workspace_id);
    }

    pub(super) fn asked_old_file(&mut self, slot: OldFilePath, request_id: u64) {
        self.old_files.asked(slot, request_id);
        self.old_files_in_flight += 1;
        #[cfg(test)]
        {
            self.old_file_requests += 1;
        }
    }

    /// A `GitOldFile` answer, which names no comparison: the slot is the one its request
    /// waits on. A failure marks nothing and is only logged: nobody asked for the marks,
    /// so there is nothing to report (ADR 0050).
    pub(super) fn accept_old_file(
        &mut self,
        workspace_id: WorkspaceId,
        path: &RelativePath,
        request_id: u64,
        result: Result<OldFile, String>,
    ) -> bool {
        self.old_files_in_flight = self.old_files_in_flight.saturating_sub(1);
        let Some(slot) = self
            .old_files
            .pending
            .iter()
            .find(|((id, pending, _), asked)| {
                **asked == request_id && *id == workspace_id && pending == path
            })
            .map(|(slot, _)| slot.clone())
        else {
            return false;
        };
        let text = match result {
            Ok(OldFile::Text(text)) => Some(text.into()),
            Ok(OldFile::Added) => Some("".into()),
            Ok(OldFile::None) => None,
            Err(error) => {
                tracing::debug!(path = %slot.1, %error, "no change marks");
                None
            }
        };
        self.old_files.settle(&slot, request_id);
        self.old_files_generation += 1;
        self.old_files
            .answers
            .insert(slot, (self.old_files_generation, text));
        true
    }

    /// Whether a bare "does not support" `Error` is an older Server refusing `GitOldFile`:
    /// one is in flight. That Server is not asked again (ADR 0050).
    pub(super) fn refused_old_file(&mut self) -> bool {
        if self.old_files_in_flight == 0 {
            return false;
        }
        self.old_files_in_flight -= 1;
        self.old_files_unsupported = true;
        self.old_files.clear_pending();
        tracing::debug!("the Server predates change marks");
        true
    }

    pub(super) fn fold_directory(&mut self, workspace_id: WorkspaceId, path: &RelativePath) {
        self.directories
            .retain(|(id, listed)| *id != workspace_id || !listed.starts_with(path));
    }

    /// Retain visible contents during refresh; invalidate in-flight answers before
    /// issuing replacements, including requests whose first answer has not arrived.
    pub(super) fn refresh_files(
        &mut self,
        workspace_id: WorkspaceId,
        shown: Option<&RelativePath>,
    ) -> Vec<RelativePathBuf> {
        let directories = self
            .directories
            .keys()
            .filter(|(id, _)| *id == workspace_id)
            .map(|(_, path)| path.clone())
            .collect();
        self.files
            .answers
            .retain(|(id, path), _| *id != workspace_id || shown == Some(path.as_relative_path()));
        self.directories
            .pending
            .retain(|(id, _), _| *id != workspace_id);
        self.files.pending.retain(|(id, _), _| *id != workspace_id);
        directories
    }

    /// A `GitDiff` answer: one file of one commit when its request asked for that
    /// (ADR 0046), otherwise a file of the Workspace against its comparison.
    pub(super) fn accept_git_diff(
        &mut self,
        request_id: u64,
        workspace_id: WorkspaceId,
        path: RelativePathBuf,
        result: Result<FileDiff, String>,
    ) -> bool {
        if let Some(slot) = self.pending_commit_diffs.remove(&request_id) {
            if slot.0 != workspace_id || slot.2 != path {
                return false;
            }
            self.commit_diffs.insert(slot, result);
            return true;
        }
        if !self.diffs.land((workspace_id, path), request_id, result) {
            return false;
        }
        self.diffs_generation += 1;
        true
    }

    pub(super) fn accept_commit(
        &mut self,
        slot: (WorkspaceId, String),
        request_id: u64,
        result: Result<CommitDetails, String>,
    ) -> bool {
        self.commits.land(slot, request_id, result)
    }

    /// A Git History page: the first replaces what is shown, a later one extends it when it
    /// walked from the same commit.
    pub(super) fn accept_log(
        &mut self,
        workspace_id: WorkspaceId,
        request_id: u64,
        result: Result<GitLog, String>,
    ) -> bool {
        let Some((pending, skip)) = self.pending_logs.get(&workspace_id).copied() else {
            return false;
        };
        if pending != request_id {
            return false;
        }
        self.pending_logs.remove(&workspace_id);
        // ponytail: a failed page shows as the end of Git History; the next refresh asks again.
        let page = result.unwrap_or_default();
        match self.logs.get_mut(&workspace_id) {
            Some(log) if skip > 0 && log.from == page.from => {
                log.commits.extend(page.commits);
                log.more = page.more;
            }
            _ if skip > 0 => {}
            _ => {
                self.logs.insert(workspace_id, page);
            }
        }
        true
    }

    /// A Git log page: Git History's when it is the one that Workspace waits on, else a
    /// Git Graph Pane's (ADR 0079). Whether one took it.
    pub(super) fn accept_any_log(
        &mut self,
        workspace_id: WorkspaceId,
        request_id: u64,
        result: Result<GitLog, String>,
    ) -> bool {
        if self
            .pending_logs
            .get(&workspace_id)
            .is_some_and(|(pending, _)| *pending == request_id)
        {
            self.accept_log(workspace_id, request_id, result)
        } else {
            self.accept_graph_log(request_id, result).is_some()
        }
    }

    /// A Git Graph page, by the request it answers: the first replaces what is shown, a
    /// later one extends it when it walked from the same commits. Which Tab it was for.
    pub(super) fn accept_graph_log(
        &mut self,
        request_id: u64,
        result: Result<GitLog, String>,
    ) -> Option<PaneId> {
        let (pane_id, skip) = self
            .pending_graph_logs
            .iter()
            .find(|(_, (pending, _))| *pending == request_id)
            .map(|(pane_id, (_, skip))| (*pane_id, *skip))?;
        self.pending_graph_logs.remove(&pane_id);
        self.graph_generation += 1;
        match (self.graph_logs.get_mut(&pane_id), result) {
            (Some(Ok(log)), Ok(page)) if skip > 0 && log.from == page.from => {
                log.commits.extend(page.commits);
                log.more = page.more;
            }
            // shortcut: a failed later page ends the list; Refresh asks again.
            (Some(Ok(log)), Err(_)) if skip > 0 => log.more = false,
            _ if skip > 0 => {}
            (shown, Ok(mut page)) => {
                // A walk from `HEAD` alone sends no refs; the tree keeps the last ones.
                if let Some(Ok(shown)) = shown
                    && page.refs.is_empty()
                {
                    page.refs = std::mem::take(&mut shown.refs);
                    page.user_email = shown.user_email.take();
                }
                self.graph_logs.insert(pane_id, Ok(page));
            }
            (_, Err(error)) => {
                self.graph_logs.insert(pane_id, Err(error));
            }
        }
        Some(pane_id)
    }

    pub(super) fn accept_directory(
        &mut self,
        slot: ResourcePath,
        request_id: u64,
        result: Result<DirectoryListing, String>,
    ) -> bool {
        self.directories.land(slot, request_id, result)
    }

    pub(super) fn accept_file(
        &mut self,
        slot: ResourcePath,
        request_id: u64,
        result: Result<FileContent, String>,
    ) -> bool {
        if !self.files.settle(&slot, request_id) {
            return false;
        }
        if self
            .files
            .get(&slot)
            .is_none_or(|(_, cached)| *cached != result)
        {
            self.files_generation += 1;
            self.files
                .answers
                .insert(slot, (self.files_generation, result));
        }
        true
    }
}

impl Condr {
    /// The working tree moved: asks again for every cached listing of the Workspace and
    /// for the file its Preview Pane shows, keeping the old answers on screen until the new
    /// ones land. Every other cached file is dropped rather than refetched; a Tab that
    /// comes back to one asks for it again.
    pub(super) fn refresh_workspace_files(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let shown = connection.session().and_then(|session| {
            let (_, pane) = session.viewer_pane(workspace_id, ViewerKind::File)?;
            Some(pane.viewer()?.path()?.to_relative_path_buf())
        });
        let directories = connection
            .resources
            .refresh_files(workspace_id, shown.as_deref());
        self.preview_pane
            .images
            .refresh(key, workspace_id, shown.as_deref());
        for path in directories {
            self.request_directory(key, workspace_id, path);
        }
        if let Some(path) = shown {
            self.request_file(key, workspace_id, path);
        }
    }

    /// The Workspace's Git state changed: the model takes it, every diff of its working
    /// tree is stale, and Git History and Git Graph ask again when what they walk from
    /// moved.
    pub(super) fn workspace_git_changed(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        git: Option<WorkspaceGitSnapshot>,
    ) {
        let Some(connection) = self.connection(key) else {
            return;
        };
        // `HEAD` moved in the repository Git History shows: it shows the new commits
        // (ADR 0046, ADR 0073).
        let head = git
            .as_ref()
            .and_then(|git| self.git_history_repository(key, workspace_id, git))
            .and_then(|repository| repository.head.clone());
        let head_moved = connection
            .resources
            .logs
            .get(&workspace_id)
            .is_some_and(|log| head.is_some_and(|head| log.from.first() != head.commit.as_ref()));
        // Git Graph walks every ref: `HEAD` or its upstream moving asks again (ADR 0079).
        let tips = |git: Option<&WorkspaceGitSnapshot>| {
            git.and_then(|git| self.git_history_repository(key, workspace_id, git))
                .map(|repository| (repository.head.clone(), repository.upstream))
        };
        let graph_moved =
            tips(connection.model.workspace_git.get(&workspace_id)) != tips(git.as_ref());
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        match git {
            Some(git) => connection.model.workspace_git.insert(workspace_id, git),
            None => connection.model.workspace_git.remove(&workspace_id),
        };
        self.forget_workspace_diffs(key, workspace_id);
        if head_moved {
            self.reload_git_history(key, workspace_id);
        }
        if graph_moved {
            self.reload_git_graph(key, workspace_id);
        }
    }

    /// The Workspace's files changed: listings, the previewed file and run configurations
    /// are asked again, the old answers showing meanwhile. Whether the diffs went stale
    /// too, because the person's own Refresh landed (ADR 0046).
    pub(super) fn workspace_files_changed(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
    ) -> bool {
        self.refresh_workspace_files(key, workspace_id);
        self.refresh_run_settings(key, workspace_id);
        // Refresh refetches the shown diff too, which a scan that found no change would
        // leave.
        let refreshed = self
            .right_sidebar
            .refreshing
            .remove(&(key, workspace_id))
            .is_some();
        if refreshed {
            self.forget_workspace_diffs(key, workspace_id);
        }
        refreshed
    }

    /// Forgets the requests in flight on `key`: their answers will never come once the
    /// connection they were sent on is gone, and a Bootstrap has just replaced every
    /// cache they would have filled. Without this a listing or file stays "pending" and
    /// is never asked for again.
    pub(super) fn clear_pending_requests(&mut self, key: ConnectionKey) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        connection.resources.clear_pending();
        // A save's answer will not come either: Settings stays and Run Configurations takes
        // OK again, as after a refusal, and both show what the Server answers when asked anew.
        if self.repository_saves_waiting() == 0 {
            self.settings_leave = None;
        }
        if let Some(dialog) = self.run.configurations.as_mut() {
            dialog.forget_save(key);
        }
    }

    /// What this Client keeps of `key`'s Workspaces and Tabs follows its Session: the
    /// same retention rules handle a closed Workspace and a replaced connection.
    pub(super) fn prune_workspace_views(&mut self, key: ConnectionKey, cx: &mut App) {
        // A Team log viewer opened or closed: the Team logs watched follow (ADR 0082).
        if let Some(connection) = self.connection_mut(key) {
            connection.sync_team_log_watch();
        }
        let session = self
            .connection(key)
            .and_then(|connection| connection.session());
        let closing: Vec<PaneId> = self
            .preview_pane
            .editors
            .keys()
            .filter(|(editor_key, pane_id)| {
                *editor_key == key && !viewer_is(session, *pane_id, ViewerKind::File)
            })
            .map(|(_, pane_id)| *pane_id)
            .collect();
        for pane_id in closing {
            self.keep_unsaved(key, pane_id, cx);
        }
        let Some(connection) = self
            .connections
            .iter_mut()
            .find(|connection| connection.key == key)
        else {
            return;
        };
        let session = connection.session();
        self.right_sidebar.retain_session(key, session);
        self.diff_pane.retain_session(key, session);
        self.git_graph.retain_session(key, session);
        release_images(self.preview_pane.retain_session(key, session), cx);
        let gone: Vec<PaneId> = connection
            .resources
            .graph_logs
            .keys()
            .copied()
            .filter(|pane_id| !viewer_is(session, *pane_id, ViewerKind::GitGraph))
            .collect();
        for pane_id in gone {
            connection.resources.graph_logs.remove(&pane_id);
        }
        let live = connection
            .session()
            .into_iter()
            .flat_map(Session::workspaces)
            .map(Workspace::id)
            .collect();
        connection.resources.retain_workspaces(&live);
    }

    /// `key` is gone: nothing this Client kept of its Workspaces and Tabs stays.
    pub(super) fn clear_workspace_views(&mut self, key: ConnectionKey, cx: &mut App) {
        let closing: Vec<PaneId> = self
            .preview_pane
            .editors
            .keys()
            .filter(|(editor_key, _)| *editor_key == key)
            .map(|(_, pane_id)| *pane_id)
            .collect();
        for pane_id in closing {
            self.keep_unsaved(key, pane_id, cx);
        }
        self.right_sidebar.retain_session(key, None);
        self.diff_pane.retain_session(key, None);
        self.git_graph.retain_session(key, None);
        release_images(self.preview_pane.retain_session(key, None), cx);
        self.clear_pending_requests(key);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FileContent, HashSet, RelativePath, RelativePathBuf, WorkspaceId, WorkspaceResources,
    };

    fn text(value: &str) -> Result<FileContent, String> {
        Ok(FileContent::Text {
            text: value.into(),
            version: None,
            lossy: false,
        })
    }

    #[test]
    fn a_log_page_goes_to_git_history_when_it_waits_on_it_and_else_to_a_git_graph() {
        let workspace = WorkspaceId::from_u64(1);
        let pane = condr_core::PaneId::from_u64(2);
        let page = |commit: &str| {
            Ok(condr_core::GitLog {
                from: vec![commit.into()],
                ..Default::default()
            })
        };
        let mut resources = WorkspaceResources::default();
        resources.pending_logs.insert(workspace, (30, 0));
        resources.pending_graph_logs.insert(pane, (31, 0));
        assert!(resources.accept_any_log(workspace, 31, page("graph")));
        assert!(resources.graph_logs.contains_key(&pane));
        assert!(resources.logs.is_empty(), "History still waits on its own");
        assert!(resources.accept_any_log(workspace, 30, page("history")));
        assert_eq!(resources.logs[&workspace].from, ["history"]);
        assert!(!resources.accept_any_log(workspace, 30, page("again")));
    }

    #[test]
    fn only_the_latest_request_can_replace_an_answer_or_finish_loading() {
        let slot = (WorkspaceId::from_u64(1), RelativePathBuf::from("README.md"));
        let mut resources = WorkspaceResources::default();
        resources.files.asked(slot.clone(), 10);
        assert!(resources.accept_file(slot.clone(), 10, text("original")));
        let generation = resources.files_generation;
        resources.files.asked(slot.clone(), 11);
        resources.refresh_files(slot.0, Some(&slot.1));
        resources.files.asked(slot.clone(), 12);
        assert!(!resources.accept_file(slot.clone(), 11, text("obsolete")));
        assert!(resources.files.is_pending(&slot));
        assert_eq!(resources.files.get(&slot).unwrap().1, text("original"));
        assert!(resources.accept_file(slot.clone(), 12, text("original")));
        assert_eq!(resources.files_generation, generation);
        assert!(!resources.accept_file(slot.clone(), 12, text("duplicate")));
        resources.files.asked(slot.clone(), 13);
        assert!(resources.accept_file(slot.clone(), 13, text("new")));
        assert_eq!(resources.files.get(&slot).unwrap().1, text("new"));
        assert_eq!(resources.files_generation, generation + 1);
    }

    #[test]
    fn changing_diff_base_rejects_the_previous_comparison() {
        let slot = (WorkspaceId::from_u64(1), RelativePathBuf::from("main.rs"));
        let mut resources = WorkspaceResources::default();
        resources.diffs.asked(slot.clone(), 20);
        resources.invalidate_diffs(slot.0);
        resources.diffs.asked(slot.clone(), 21);
        assert!(!resources.accept_git_diff(
            20,
            slot.0,
            slot.1.clone(),
            Err("old HEAD result".into())
        ));
        assert!(resources.diffs.is_empty());
        assert!(resources.diffs.is_pending(&slot));
        assert!(resources.accept_git_diff(
            21,
            slot.0,
            slot.1.clone(),
            Err("new base result".into())
        ));
        assert_eq!(
            resources.diffs.get(&slot),
            Some(&Err("new base result".into()))
        );
    }

    #[test]
    fn folded_directories_ignore_late_answers_and_refresh_only_live_listings() {
        let mut resources = WorkspaceResources::default();
        let workspace = WorkspaceId::from_u64(1);
        let root = (workspace, RelativePathBuf::new());
        let child = (workspace, RelativePathBuf::from("src/app"));
        resources.directories.asked(root.clone(), 30);
        assert!(resources.accept_directory(root, 30, Err("root".into())));
        resources.directories.asked(child.clone(), 31);
        resources.fold_directory(workspace, RelativePath::new("src"));
        assert!(!resources.accept_directory(child.clone(), 31, Err("late".into())));
        assert!(resources.directories.get(&child).is_none());
        assert_eq!(
            resources.refresh_files(workspace, None),
            vec![RelativePathBuf::new()]
        );
        resources.directories.asked(child.clone(), 32);
        assert!(resources.accept_directory(child, 32, Err("reopened".into())));
    }

    #[test]
    fn closing_workspace_or_bootstrapping_invalidates_all_resource_kinds() {
        let mut resources = WorkspaceResources::default();
        let closed = (WorkspaceId::from_u64(1), RelativePathBuf::from("file"));
        let live = (WorkspaceId::from_u64(2), RelativePathBuf::from("file"));
        for slot in [&closed, &live] {
            resources.files.asked(slot.clone(), 40);
            resources.diffs.asked(slot.clone(), 41);
            resources.directories.asked(slot.clone(), 42);
        }
        resources.retain_workspaces(&HashSet::from([live.0]));
        assert!(!resources.accept_file(closed.clone(), 40, text("late")));
        assert!(!resources.accept_git_diff(41, closed.0, closed.1.clone(), Err("late".into())));
        assert!(!resources.accept_directory(closed, 42, Err("late".into())));
        assert!(resources.accept_file(live.clone(), 40, text("live")));
        resources.reset();
        assert!(!resources.accept_git_diff(
            41,
            live.0,
            live.1.clone(),
            Err("pre-bootstrap".into())
        ));
        assert!(!resources.accept_directory(live, 42, Err("pre-bootstrap".into())));
        assert!(resources.files.is_empty());
    }

    #[test]
    fn commits_and_their_diffs_take_only_the_latest_answer() {
        let mut resources = WorkspaceResources::default();
        let workspace = WorkspaceId::from_u64(1);
        let commit = (workspace, "abc".to_owned());
        resources.commits.asked(commit.clone(), 50);
        resources.commits.asked(commit.clone(), 51);
        assert!(!resources.accept_commit(commit.clone(), 50, Err("old".into())));
        assert!(resources.accept_commit(commit.clone(), 51, Err("new".into())));
        let path = RelativePathBuf::from("main.rs");
        let commit_path = (workspace, "abc".to_owned(), path.clone());
        resources
            .pending_commit_diffs
            .insert(52, commit_path.clone());
        let other = RelativePathBuf::from("other.rs");
        assert!(!resources.accept_git_diff(52, workspace, other, Err("wrong path".into())));
        resources.pending_commit_diffs.insert(53, commit_path);
        assert!(resources.accept_git_diff(53, workspace, path, Err("diff".into())));
        assert!(
            resources.diffs.is_empty(),
            "a commit's diff is not the Workspace's"
        );
        resources.retain_workspaces(&HashSet::new());
        assert!(resources.commits.get(&commit).is_none());
        assert!(resources.commit_diffs.is_empty());
    }

    #[test]
    fn old_files_take_the_latest_answer_and_an_older_servers_refusal_is_theirs() {
        use condr_core::OldFile;
        use condr_core::protocol::DiffBase;
        let workspace = WorkspaceId::from_u64(1);
        let path = RelativePathBuf::from("src/lib.rs");
        let head = (workspace, path.clone(), DiffBase::Head);
        let base = (workspace, path.clone(), DiffBase::MergeBase);
        let mut resources = WorkspaceResources::default();

        // The answer lands in the comparison its request asked for.
        resources.asked_old_file(base.clone(), 1);
        assert!(resources.accept_old_file(workspace, &path, 1, Ok(OldFile::Added)));
        assert_eq!(
            resources.old_files.get(&base).unwrap().1.as_deref(),
            Some("")
        );
        assert!(resources.old_files.get(&head).is_none());

        // A Git change drops the answer and what was asked; the late reply lands nowhere.
        resources.asked_old_file(head.clone(), 2);
        resources.invalidate_diffs(workspace);
        assert!(resources.old_files.wants(&head) && resources.old_files.wants(&base));
        assert!(!resources.accept_old_file(workspace, &path, 2, Ok(OldFile::None)));
        resources.asked_old_file(head.clone(), 3);
        assert!(resources.accept_old_file(workspace, &path, 3, Err("gone".into())));
        assert_eq!(resources.old_files.get(&head).unwrap().1, None);

        // No request in flight: a bare refusal is someone else's.
        assert!(!resources.refused_old_file());
        // An older Server answers each request with one; it is not asked again.
        resources.asked_old_file(base.clone(), 4);
        resources.invalidate_diffs(workspace);
        assert!(resources.refused_old_file());
        assert!(resources.old_files_unsupported);
        assert!(!resources.refused_old_file());

        // A Bootstrap may be a different Server.
        resources.asked_old_file(head.clone(), 5);
        resources.reset();
        assert!(!resources.old_files_unsupported);
        assert!(resources.old_files.wants(&head));
        // A recovery Bootstrap keeps the connection: a refusal sent before it is still theirs.
        assert!(resources.refused_old_file());
        // A closed connection answers nothing more.
        resources.asked_old_file(head.clone(), 6);
        resources.connection_closed();
        assert!(!resources.refused_old_file());
    }
}
