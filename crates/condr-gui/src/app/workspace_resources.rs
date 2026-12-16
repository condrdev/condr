//! What a Device answered about its Workspaces, one core per kind: files, diffs, Git logs
//! and repository settings. Each asks through the connection's Outbox, takes only the
//! answer its latest request waits on, and drops what it kept with the connection, a
//! Bootstrap or the Workspace. Here too is the glue that asks again when a Workspace's
//! files or Git state move.

mod diffs;
mod files;
mod git_log;
mod repositories;

pub(super) use diffs::DeviceDiffs;
pub(super) use files::DeviceFiles;
pub(super) use git_log::DeviceGitLog;
pub(super) use repositories::{DeviceRepositories, RepositoryAnswer};

use super::*;
use condr_core::protocol::DiffBase;

type ResourcePath = (WorkspaceId, RelativePathBuf);

/// A Workspace, a path in it and what that path is compared with.
pub(super) type OldFilePath = (WorkspaceId, RelativePathBuf, DiffBase);

/// A Workspace, a commit id and a path in that commit.
pub(super) type CommitPath = (WorkspaceId, String, RelativePathBuf);

/// Answers from the Server by key, and the request each key still waits on: only the
/// latest request's answer lands, so a late answer to an older one is dropped.
struct Fetched<K, V> {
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
    fn get(&self, key: &K) -> Option<&V> {
        self.answers.get(key)
    }

    fn is_pending(&self, key: &K) -> bool {
        self.pending.contains_key(key)
    }

    /// Neither answered nor asked for, so it is still to be asked.
    fn wants(&self, key: &K) -> bool {
        !self.answers.contains_key(key) && !self.pending.contains_key(key)
    }

    fn asked(&mut self, key: K, request_id: u64) {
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
    fn replace(&mut self, key: K, answer: V) {
        self.pending.remove(&key);
        self.answers.insert(key, answer);
    }

    /// Keeps `answer` when it answers the request `key` waits on.
    fn land(&mut self, key: K, request_id: u64, answer: V) -> bool {
        if !self.settle(&key, request_id) {
            return false;
        }
        self.answers.insert(key, answer);
        true
    }

    fn keys(&self) -> impl Iterator<Item = &K> {
        self.answers.keys()
    }

    #[cfg(test)]
    fn pending_keys(&self) -> impl Iterator<Item = &K> {
        self.pending.keys()
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.answers.is_empty()
    }

    fn retain(&mut self, keep: impl Fn(&K) -> bool) {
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
        let directories = connection.files.refresh(workspace_id, shown.as_deref());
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

    /// The model took a Workspace's new Git state over `previous`: the diffs, Git History
    /// and Git Graph follow.
    pub(super) fn workspace_git_changed(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        previous: Option<WorkspaceGitSnapshot>,
    ) {
        let Some(connection) = self.connection(key) else {
            return;
        };
        let git = connection.model.workspace_git().get(&workspace_id);
        // `HEAD` moved in the repository Git History shows: it shows the new commits
        // (ADR 0046, ADR 0073).
        let head = git
            .and_then(|git| self.git_history_repository(key, workspace_id, git))
            .and_then(|repository| repository.head.clone());
        let head_moved = connection
            .git_log
            .history
            .log(workspace_id)
            .is_some_and(|log| {
                let from = log.as_ref().ok().and_then(|log| log.from.first());
                head.is_some_and(|head| from != head.commit.as_ref())
            });
        // Git Graph walks every ref: `HEAD` or its upstream moving asks again (ADR 0079).
        let tips = |git: Option<&WorkspaceGitSnapshot>| {
            git.and_then(|git| self.git_history_repository(key, workspace_id, git))
                .map(|repository| (repository.head.clone(), repository.upstream))
        };
        let graph_moved = tips(previous.as_ref()) != tips(git);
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

    /// The repository saves sent to `key` are not answered: Settings stays and Run
    /// Configurations takes OK again, as after a refusal, and both show what the Server
    /// answers when asked anew.
    pub(super) fn forget_repository_saves(&mut self, key: ConnectionKey) {
        if self.connection(key).is_none() {
            return;
        }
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
        let live = session
            .into_iter()
            .flat_map(Session::workspaces)
            .map(Workspace::id)
            .collect();
        connection.files.retain(&live);
        connection.diffs.retain(&live);
        connection.repositories.retain(&live);
        let session = connection.model.session();
        connection.git_log.retain(&live, |pane_id| {
            viewer_is(session, pane_id, ViewerKind::GitGraph)
        });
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
        self.forget_repository_saves(key);
    }
}
