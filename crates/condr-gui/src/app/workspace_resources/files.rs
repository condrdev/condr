//! What a Device answered about its Workspaces' files: the Files sidebar's listings and
//! the files Preview Panes show, each asked for once and kept until it goes stale.

use super::{Fetched, ResourcePath};
use crate::app::outbox::Outbox;
use condr_core::protocol::{FilesRequest, PathRequest};
use condr_core::{DirectoryListing, FileContent, WorkspaceId};
use relative_path::{RelativePath, RelativePathBuf};
use std::collections::HashSet;

#[derive(Default)]
pub(in crate::app) struct DeviceFiles {
    directories: Fetched<ResourcePath, Result<DirectoryListing, String>>,
    /// An unchanged answer keeps its generation and therefore its Editor and viewport.
    files: Fetched<ResourcePath, (u64, Result<FileContent, String>)>,
    generation: u64,
}

fn slot(workspace_id: WorkspaceId, path: &RelativePath) -> ResourcePath {
    (workspace_id, path.to_relative_path_buf())
}

impl DeviceFiles {
    pub(in crate::app) fn listing(
        &self,
        workspace_id: WorkspaceId,
        path: &RelativePath,
    ) -> Option<&Result<DirectoryListing, String>> {
        self.directories.get(&slot(workspace_id, path))
    }

    /// Whether `path`'s listing is neither known nor on its way.
    pub(in crate::app) fn listing_wanted(
        &self,
        workspace_id: WorkspaceId,
        path: &RelativePath,
    ) -> bool {
        self.directories.wants(&slot(workspace_id, path))
    }

    /// Asks for `path`'s listing; only this request's answer lands.
    pub(in crate::app) fn list(
        &mut self,
        outbox: &mut Outbox,
        workspace_id: WorkspaceId,
        path: RelativePathBuf,
    ) {
        if let Some(request_id) = outbox.call(FilesRequest::ListDirectory(PathRequest {
            workspace_id,
            path: path.clone(),
        })) {
            self.directories.asked((workspace_id, path), request_id);
        }
    }

    /// A folded directory's listings, its own and the ones under it, go; an answer on its
    /// way lands nowhere.
    pub(in crate::app) fn fold(&mut self, workspace_id: WorkspaceId, path: &RelativePath) {
        self.directories
            .retain(|(id, listed)| *id != workspace_id || !listed.starts_with(path));
    }

    /// The file at `path` with the generation it landed at.
    pub(in crate::app) fn file(
        &self,
        workspace_id: WorkspaceId,
        path: &RelativePath,
    ) -> Option<&(u64, Result<FileContent, String>)> {
        self.files.get(&slot(workspace_id, path))
    }

    pub(in crate::app) fn file_pending(
        &self,
        workspace_id: WorkspaceId,
        path: &RelativePath,
    ) -> bool {
        self.files.is_pending(&slot(workspace_id, path))
    }

    /// Asks for the file at `path`; only this request's answer lands.
    pub(in crate::app) fn read(
        &mut self,
        outbox: &mut Outbox,
        workspace_id: WorkspaceId,
        path: RelativePathBuf,
    ) {
        if let Some(request_id) = outbox.call(FilesRequest::ReadFile(PathRequest {
            workspace_id,
            path: path.clone(),
        })) {
            self.files.asked((workspace_id, path), request_id);
        }
    }

    /// The Workspace's files changed: the listings it keeps are returned to be asked again,
    /// and they stay on screen until the new ones land; of its files only `shown` stays.
    /// Answers on their way, first ones included, land nowhere.
    pub(in crate::app) fn refresh(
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

    pub(in crate::app) fn directory_answered(
        &mut self,
        workspace_id: WorkspaceId,
        path: RelativePathBuf,
        request_id: u64,
        result: Result<DirectoryListing, String>,
    ) -> bool {
        self.directories
            .land((workspace_id, path), request_id, result)
    }

    /// Whether the answer landed; an unchanged one keeps the generation it had.
    pub(in crate::app) fn file_answered(
        &mut self,
        workspace_id: WorkspaceId,
        path: RelativePathBuf,
        request_id: u64,
        result: Result<FileContent, String>,
    ) -> bool {
        let slot = (workspace_id, path);
        if !self.files.settle(&slot, request_id) {
            return false;
        }
        if self
            .files
            .get(&slot)
            .is_none_or(|(_, cached)| *cached != result)
        {
            self.generation += 1;
            self.files.answers.insert(slot, (self.generation, result));
        }
        true
    }

    pub(in crate::app) fn connection_closed(&mut self) {
        self.directories.clear_pending();
        self.files.clear_pending();
    }

    /// A Bootstrap replaced the structure: every answer goes, to be asked again.
    pub(in crate::app) fn bootstrapped(&mut self) {
        self.directories.clear();
        self.files.clear();
        self.generation += 1;
    }

    pub(in crate::app) fn retain(&mut self, live: &HashSet<WorkspaceId>) {
        self.directories.retain(|(id, _)| live.contains(id));
        self.files.retain(|(id, _)| live.contains(id));
    }

    #[cfg(test)]
    pub(in crate::app) fn generation(&self) -> u64 {
        self.generation
    }

    /// The listings asked for and not answered.
    #[cfg(test)]
    pub(in crate::app) fn listings_pending(&self) -> impl Iterator<Item = &ResourcePath> {
        self.directories.pending_keys()
    }

    #[cfg(test)]
    pub(in crate::app) fn cached_listings(&self) -> impl Iterator<Item = &ResourcePath> {
        self.directories.keys()
    }

    /// The files asked for and not answered.
    #[cfg(test)]
    pub(in crate::app) fn files_pending(&self) -> impl Iterator<Item = &ResourcePath> {
        self.files.pending_keys()
    }

    #[cfg(test)]
    pub(in crate::app) fn cached_files(&self) -> impl Iterator<Item = &ResourcePath> {
        self.files.keys()
    }

    /// A listing on its way, as if it had been sent as `request_id`.
    #[cfg(test)]
    pub(in crate::app) fn asked_directory(
        &mut self,
        workspace_id: WorkspaceId,
        path: RelativePathBuf,
        request_id: u64,
    ) {
        self.directories.asked((workspace_id, path), request_id);
    }

    /// A file on its way, as if it had been sent as `request_id`.
    #[cfg(test)]
    pub(in crate::app) fn asked_file(
        &mut self,
        workspace_id: WorkspaceId,
        path: RelativePathBuf,
        request_id: u64,
    ) {
        self.files.asked((workspace_id, path), request_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Result<FileContent, String> {
        Ok(FileContent::Text {
            text: value.into(),
            version: None,
            lossy: false,
        })
    }

    #[test]
    fn only_the_latest_request_can_replace_an_answer_or_finish_loading() {
        let (workspace, path) = (WorkspaceId::from_u64(1), RelativePathBuf::from("README.md"));
        let mut files = DeviceFiles::default();
        files.files.asked((workspace, path.clone()), 10);
        assert!(files.file_answered(workspace, path.clone(), 10, text("original")));
        let generation = files.generation;
        files.files.asked((workspace, path.clone()), 11);
        files.refresh(workspace, Some(&path));
        files.files.asked((workspace, path.clone()), 12);
        assert!(!files.file_answered(workspace, path.clone(), 11, text("obsolete")));
        assert!(files.file_pending(workspace, &path));
        assert_eq!(files.file(workspace, &path).unwrap().1, text("original"));
        assert!(files.file_answered(workspace, path.clone(), 12, text("original")));
        assert_eq!(files.generation, generation);
        assert!(!files.file_answered(workspace, path.clone(), 12, text("duplicate")));
        files.files.asked((workspace, path.clone()), 13);
        assert!(files.file_answered(workspace, path.clone(), 13, text("new")));
        assert_eq!(files.file(workspace, &path).unwrap().1, text("new"));
        assert_eq!(files.generation, generation + 1);
    }

    #[test]
    fn folded_directories_ignore_late_answers_and_refresh_only_live_listings() {
        let mut files = DeviceFiles::default();
        let workspace = WorkspaceId::from_u64(1);
        let (root, child) = (RelativePathBuf::new(), RelativePathBuf::from("src/app"));
        files.directories.asked((workspace, root.clone()), 30);
        assert!(files.directory_answered(workspace, root, 30, Err("root".into())));
        files.directories.asked((workspace, child.clone()), 31);
        files.fold(workspace, RelativePath::new("src"));
        assert!(!files.directory_answered(workspace, child.clone(), 31, Err("late".into())));
        assert!(files.listing(workspace, &child).is_none());
        assert_eq!(files.refresh(workspace, None), vec![RelativePathBuf::new()]);
        files.directories.asked((workspace, child.clone()), 32);
        assert!(files.directory_answered(workspace, child, 32, Err("reopened".into())));
    }

    #[test]
    fn a_closed_workspace_or_a_bootstrap_drops_what_was_asked() {
        let mut files = DeviceFiles::default();
        let path = RelativePathBuf::from("file");
        let (closed, live) = (WorkspaceId::from_u64(1), WorkspaceId::from_u64(2));
        for workspace in [closed, live] {
            files.files.asked((workspace, path.clone()), 40);
            files.directories.asked((workspace, path.clone()), 42);
        }
        files.retain(&HashSet::from([live]));
        assert!(!files.file_answered(closed, path.clone(), 40, text("late")));
        assert!(!files.directory_answered(closed, path.clone(), 42, Err("late".into())));
        assert!(files.file_answered(live, path.clone(), 40, text("live")));
        files.bootstrapped();
        assert!(!files.directory_answered(live, path.clone(), 42, Err("pre-bootstrap".into())));
        assert!(files.files.is_empty());
    }
}
