//! What a Device answered about its Workspaces' diffs: a file of the working tree against
//! the comparison its Workspace chose and one file of one commit, as Diff Panes show them
//! (ADR 0046), and the side a Preview Pane's change marks compare with (ADR 0050).

use super::{CommitPath, Fetched, OldFilePath, ResourcePath};
use crate::app::outbox::Outbox;
use condr_core::protocol::{DiffBase, WorkspaceRequest};
use condr_core::{FileDiff, OldFile, WorkspaceId};
use relative_path::{RelativePath, RelativePathBuf};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Default)]
pub(in crate::app) struct DeviceDiffs {
    diffs: Fetched<ResourcePath, Result<FileDiff, String>>,
    /// Moves on when a diff lands or the Workspace's go stale.
    generation: u64,
    /// One file of one commit; a commit never changes, so only a Bootstrap drops them.
    commit_diffs: HashMap<CommitPath, Result<FileDiff, String>>,
    /// The `GitDiff` requests for them; the reply names only the path.
    pending_commit_diffs: HashMap<u64, CommitPath>,
    /// The side each Preview Pane's file is compared with, with the generation it landed
    /// at; `None` marks nothing.
    old_files: Fetched<OldFilePath, (u64, Option<Arc<str>>)>,
    old_files_generation: u64,
    /// `GitOldFile` requests sent and not answered, dropped ones included: an older Server
    /// answers each with a bare `Error` that names no request.
    old_files_in_flight: u32,
    /// The Server refused `GitOldFile`, so it is older; asked no more until a Bootstrap.
    old_files_unsupported: bool,
    #[cfg(test)]
    old_file_requests: u32,
}

impl DeviceDiffs {
    pub(in crate::app) fn diff(
        &self,
        workspace_id: WorkspaceId,
        path: &RelativePath,
    ) -> Option<&Result<FileDiff, String>> {
        self.diffs.get(&(workspace_id, path.to_relative_path_buf()))
    }

    pub(in crate::app) fn diff_pending(
        &self,
        workspace_id: WorkspaceId,
        path: &RelativePath,
    ) -> bool {
        self.diffs
            .is_pending(&(workspace_id, path.to_relative_path_buf()))
    }

    /// Moves on whenever a working tree's diff lands or goes stale.
    pub(in crate::app) fn generation(&self) -> u64 {
        self.generation
    }

    /// Asks for `path`'s diff against `against`, with every line as context.
    pub(in crate::app) fn request_diff(
        &mut self,
        outbox: &mut Outbox,
        workspace_id: WorkspaceId,
        path: RelativePathBuf,
        against: DiffBase,
    ) {
        if let Some(request_id) = outbox.workspace(
            workspace_id,
            WorkspaceRequest::GitDiff {
                path: path.clone(),
                against,
                full_context: true,
                commit: None,
            },
        ) {
            self.diffs.asked((workspace_id, path), request_id);
        }
    }

    pub(in crate::app) fn commit_diff(
        &self,
        slot: &CommitPath,
    ) -> Option<&Result<FileDiff, String>> {
        self.commit_diffs.get(slot)
    }

    /// Whether one file of one commit is neither known nor on its way.
    pub(in crate::app) fn commit_diff_wanted(&self, slot: &CommitPath) -> bool {
        !self.commit_diffs.contains_key(slot)
            && !self
                .pending_commit_diffs
                .values()
                .any(|pending| pending == slot)
    }

    /// Asks for one file of one commit, with every line as context.
    pub(in crate::app) fn request_commit_diff(&mut self, outbox: &mut Outbox, slot: CommitPath) {
        let (workspace_id, commit, path) = slot.clone();
        if let Some(request_id) = outbox.workspace(
            workspace_id,
            WorkspaceRequest::GitDiff {
                path,
                against: DiffBase::Head,
                full_context: true,
                commit: Some(commit),
            },
        ) {
            self.pending_commit_diffs.insert(request_id, slot);
        }
    }

    /// The Workspace's Git state or comparison moved: its diffs and old sides are asked
    /// for again. A Preview Pane keeps its marks until the new side lands.
    pub(in crate::app) fn invalidate(&mut self, workspace_id: WorkspaceId) {
        self.diffs.retain(|(id, _)| *id != workspace_id);
        self.generation += 1;
        self.old_files.retain(|(id, _, _)| *id != workspace_id);
    }

    /// Whether the Server refused `GitOldFile`: it predates change marks, and is not asked
    /// again until a Bootstrap.
    pub(in crate::app) fn old_files_unsupported(&self) -> bool {
        self.old_files_unsupported
    }

    pub(in crate::app) fn old_file(&self, slot: &OldFilePath) -> Option<&(u64, Option<Arc<str>>)> {
        self.old_files.get(slot)
    }

    pub(in crate::app) fn old_file_wanted(&self, slot: &OldFilePath) -> bool {
        self.old_files.wants(slot)
    }

    /// Asks for the side `slot` compares its file with.
    pub(in crate::app) fn request_old_file(&mut self, outbox: &mut Outbox, slot: OldFilePath) {
        let (workspace_id, path, against) = slot.clone();
        if let Some(request_id) =
            outbox.workspace(workspace_id, WorkspaceRequest::GitOldFile { path, against })
        {
            self.asked_old_file(slot, request_id);
        }
    }

    /// `slot`'s old side waits on `request_id`; a test pretends one was sent this way.
    pub(in crate::app) fn asked_old_file(&mut self, slot: OldFilePath, request_id: u64) {
        self.old_files.asked(slot, request_id);
        self.old_files_in_flight += 1;
        #[cfg(test)]
        {
            self.old_file_requests += 1;
        }
    }

    /// A `GitDiff` answer: one file of one commit when its request asked for that
    /// (ADR 0046), otherwise a file of the Workspace against its comparison.
    pub(in crate::app) fn diff_answered(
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
        self.generation += 1;
        true
    }

    /// A `GitOldFile` answer, which names no comparison: the slot is the one its request
    /// waits on. A failure marks nothing and is only logged: nobody asked for the marks,
    /// so there is nothing to report (ADR 0050).
    pub(in crate::app) fn old_file_answered(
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
    pub(in crate::app) fn refused_old_file(&mut self) -> bool {
        if self.old_files_in_flight == 0 {
            return false;
        }
        self.old_files_in_flight -= 1;
        self.old_files_unsupported = true;
        self.old_files.clear_pending();
        tracing::debug!("the Server predates change marks");
        true
    }

    /// Nothing sent on the connection is answered any more. A recovery Bootstrap keeps the
    /// connection, so only this forgets the `GitOldFile` requests in flight.
    pub(in crate::app) fn connection_closed(&mut self) {
        self.forget_pending();
        self.old_files_in_flight = 0;
    }

    /// A Bootstrap replaced the structure, maybe from another Server: every answer goes, to
    /// be asked again, change marks included.
    pub(in crate::app) fn bootstrapped(&mut self) {
        self.forget_pending();
        self.diffs.clear();
        self.generation += 1;
        self.commit_diffs.clear();
        self.old_files.clear();
        self.old_files_unsupported = false;
    }

    fn forget_pending(&mut self) {
        self.diffs.clear_pending();
        self.pending_commit_diffs.clear();
        self.old_files.clear_pending();
    }

    pub(in crate::app) fn retain(&mut self, live: &HashSet<WorkspaceId>) {
        self.diffs.retain(|(id, _)| live.contains(id));
        self.commit_diffs.retain(|(id, _, _), _| live.contains(id));
        self.pending_commit_diffs
            .retain(|_, (id, _, _)| live.contains(id));
        self.old_files.retain(|(id, _, _)| live.contains(id));
    }

    /// The `GitOldFile` requests sent, and the generation the last answer landed at.
    #[cfg(test)]
    pub(in crate::app) fn old_file_requests(&self) -> (u32, u64) {
        (self.old_file_requests, self.old_files_generation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_diff_base_rejects_the_previous_comparison() {
        let (workspace, path) = (WorkspaceId::from_u64(1), RelativePathBuf::from("main.rs"));
        let mut diffs = DeviceDiffs::default();
        diffs.diffs.asked((workspace, path.clone()), 20);
        diffs.invalidate(workspace);
        diffs.diffs.asked((workspace, path.clone()), 21);
        assert!(!diffs.diff_answered(20, workspace, path.clone(), Err("old HEAD result".into())));
        assert!(diffs.diffs.is_empty());
        assert!(diffs.diff_pending(workspace, &path));
        assert!(diffs.diff_answered(21, workspace, path.clone(), Err("new base result".into())));
        assert_eq!(
            diffs.diff(workspace, &path),
            Some(&Err("new base result".into()))
        );
    }

    #[test]
    fn a_commits_diff_takes_only_the_path_it_asked_for() {
        let mut diffs = DeviceDiffs::default();
        let workspace = WorkspaceId::from_u64(1);
        let path = RelativePathBuf::from("main.rs");
        let slot = (workspace, "abc".to_owned(), path.clone());
        diffs.pending_commit_diffs.insert(52, slot.clone());
        let other = RelativePathBuf::from("other.rs");
        assert!(!diffs.diff_answered(52, workspace, other, Err("wrong path".into())));
        assert!(diffs.commit_diff_wanted(&slot));
        diffs.pending_commit_diffs.insert(53, slot.clone());
        assert!(!diffs.commit_diff_wanted(&slot));
        assert!(diffs.diff_answered(53, workspace, path, Err("diff".into())));
        assert!(
            diffs.diffs.is_empty(),
            "a commit's diff is not the Workspace's"
        );
        diffs.retain(&HashSet::new());
        assert!(diffs.commit_diff(&slot).is_none());
    }

    #[test]
    fn old_files_take_the_latest_answer_and_an_older_servers_refusal_is_theirs() {
        let workspace = WorkspaceId::from_u64(1);
        let path = RelativePathBuf::from("src/lib.rs");
        let head = (workspace, path.clone(), DiffBase::Head);
        let base = (workspace, path.clone(), DiffBase::MergeBase);
        let mut diffs = DeviceDiffs::default();

        // The answer lands in the comparison its request asked for.
        diffs.asked_old_file(base.clone(), 1);
        assert!(diffs.old_file_answered(workspace, &path, 1, Ok(OldFile::Added)));
        assert_eq!(diffs.old_file(&base).unwrap().1.as_deref(), Some(""));
        assert!(diffs.old_file(&head).is_none());

        // A Git change drops the answer and what was asked; the late reply lands nowhere.
        diffs.asked_old_file(head.clone(), 2);
        diffs.invalidate(workspace);
        assert!(diffs.old_file_wanted(&head) && diffs.old_file_wanted(&base));
        assert!(!diffs.old_file_answered(workspace, &path, 2, Ok(OldFile::None)));
        diffs.asked_old_file(head.clone(), 3);
        assert!(diffs.old_file_answered(workspace, &path, 3, Err("gone".into())));
        assert_eq!(diffs.old_file(&head).unwrap().1, None);

        // No request in flight: a bare refusal is someone else's.
        assert!(!diffs.refused_old_file());
        // An older Server answers each request with one; it is not asked again.
        diffs.asked_old_file(base.clone(), 4);
        diffs.invalidate(workspace);
        assert!(diffs.refused_old_file());
        assert!(diffs.old_files_unsupported());
        assert!(!diffs.refused_old_file());

        // A Bootstrap may be a different Server.
        diffs.asked_old_file(head.clone(), 5);
        diffs.bootstrapped();
        assert!(!diffs.old_files_unsupported());
        assert!(diffs.old_file_wanted(&head));
        // A recovery Bootstrap keeps the connection: a refusal sent before it is still theirs.
        assert!(diffs.refused_old_file());
        // A closed connection answers nothing more.
        diffs.asked_old_file(head.clone(), 6);
        diffs.connection_closed();
        assert!(!diffs.refused_old_file());
    }
}
