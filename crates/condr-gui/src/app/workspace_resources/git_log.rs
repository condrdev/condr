//! What a Device answered about its repositories' history: Git History's log of each
//! Workspace (ADR 0046) and each Git Graph Pane's (ADR 0079), both loaded a page at a time,
//! and the commits either unfolds with the branches that reach them.

use super::Fetched;
use crate::app::outbox::Outbox;
use condr_core::protocol::{GitCommitBranchesRequest, GitCommitRequest, GitLogRequest, GitRequest};
use condr_core::{CommitDetails, GIT_LOG_PAGE, GitLog, LogFilter, LogStart, PaneId, WorkspaceId};
use relative_path::RelativePathBuf;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;

/// A commit of a Workspace's repositories, by its id.
pub(super) type CommitSlot = (WorkspaceId, String);

pub(in crate::app) struct DeviceGitLog {
    /// Git History, by Workspace; the person asks for each next page.
    pub(in crate::app) history: LogPages<WorkspaceId>,
    /// Git Graph, by Pane; its table asks for the next page as it scrolls.
    pub(in crate::app) graph: LogPages<PaneId>,
    /// Unfolded commits; a commit never changes, so only a Bootstrap drops them.
    commits: Fetched<CommitSlot, Result<CommitDetails, String>>,
    /// The branches that reach a commit, which Git Graph's details list (ADR 0079).
    commit_branches: Fetched<CommitSlot, Result<Vec<String>, String>>,
}

impl Default for DeviceGitLog {
    fn default() -> Self {
        Self {
            history: LogPages::new(LaterFailure::Keeps),
            graph: LogPages::new(LaterFailure::Ends),
            commits: Fetched::default(),
            commit_branches: Fetched::default(),
        }
    }
}

impl DeviceGitLog {
    pub(in crate::app) fn commit(
        &self,
        slot: &CommitSlot,
    ) -> Option<&Result<CommitDetails, String>> {
        self.commits.get(slot)
    }

    pub(in crate::app) fn commit_pending(&self, slot: &CommitSlot) -> bool {
        self.commits.is_pending(slot)
    }

    pub(in crate::app) fn commit_wanted(&self, slot: &CommitSlot) -> bool {
        self.commits.wants(slot)
    }

    /// Asks for a commit's details from `repository`.
    pub(in crate::app) fn request_commit(
        &mut self,
        outbox: &mut Outbox,
        (workspace_id, commit): CommitSlot,
        repository: RelativePathBuf,
    ) {
        if let Some(request_id) = outbox.call(GitRequest::GetGitCommit(GitCommitRequest {
            workspace_id,
            commit: commit.clone(),
            repository,
        })) {
            self.commits.asked((workspace_id, commit), request_id);
        }
    }

    pub(in crate::app) fn commit_branches(
        &self,
        slot: &CommitSlot,
    ) -> Option<&Result<Vec<String>, String>> {
        self.commit_branches.get(slot)
    }

    pub(in crate::app) fn commit_branches_wanted(&self, slot: &CommitSlot) -> bool {
        self.commit_branches.wants(slot)
    }

    /// Asks which branches of `repository` reach a commit.
    pub(in crate::app) fn request_commit_branches(
        &mut self,
        outbox: &mut Outbox,
        (workspace_id, commit): CommitSlot,
        repository: RelativePathBuf,
    ) {
        if let Some(request_id) =
            outbox.call(GitRequest::GetGitCommitBranches(GitCommitBranchesRequest {
                workspace_id,
                commit: commit.clone(),
                repository,
            }))
        {
            self.commit_branches
                .asked((workspace_id, commit), request_id);
        }
    }

    /// A log page: Git History's when it is the one a Workspace waits on, else a Git Graph
    /// Pane's. Whether one took it.
    pub(in crate::app) fn log_answered(
        &mut self,
        request_id: u64,
        result: Result<GitLog, String>,
    ) -> bool {
        match self.history.answered(request_id, result) {
            Ok(_) => true,
            Err(result) => self.graph.answered(request_id, result).is_ok(),
        }
    }

    pub(in crate::app) fn commit_answered(
        &mut self,
        slot: CommitSlot,
        request_id: u64,
        result: Result<CommitDetails, String>,
    ) -> bool {
        self.commits.land(slot, request_id, result)
    }

    pub(in crate::app) fn commit_branches_answered(
        &mut self,
        slot: CommitSlot,
        request_id: u64,
        result: Result<Vec<String>, String>,
    ) -> bool {
        self.commit_branches.land(slot, request_id, result)
    }

    /// Whether any commit's branches landed.
    #[cfg(all(feature = "test-support", target_os = "macos"))]
    pub(in crate::app) fn knows_commit_branches(&self) -> bool {
        self.commit_branches.keys().next().is_some()
    }

    pub(in crate::app) fn connection_closed(&mut self) {
        self.history.pending.clear();
        self.graph.pending.clear();
        self.commits.clear_pending();
        self.commit_branches.clear_pending();
    }

    /// A Bootstrap replaced the structure: every answer goes, to be asked again.
    pub(in crate::app) fn bootstrapped(&mut self) {
        self.history.clear();
        self.graph.clear();
        self.commits.clear();
        self.commit_branches.clear();
    }

    /// Only `live` Workspaces, and the Git Graph Panes `graph_pane` keeps, are still there.
    pub(in crate::app) fn retain(
        &mut self,
        live: &HashSet<WorkspaceId>,
        graph_pane: impl Fn(PaneId) -> bool,
    ) {
        self.history.retain(|id| live.contains(id));
        self.graph.retain(|pane_id| graph_pane(*pane_id));
        self.commits.retain(|(id, _)| live.contains(id));
        self.commit_branches.retain(|(id, _)| live.contains(id));
    }
}

/// What a page that fails after the first does to the list.
#[derive(Clone, Copy)]
enum LaterFailure {
    /// It keeps offering the next page, which the person may ask for again.
    Keeps,
    /// It ends the list, which would otherwise ask again as it scrolls; Refresh asks anew.
    Ends,
}

/// Logs loaded a page at a time: the first page replaces what shows once it lands, a later
/// one extends it when it walked from the same commits. Only the page each log waits on
/// lands.
pub(in crate::app) struct LogPages<K> {
    logs: HashMap<K, Result<GitLog, String>>,
    /// The page each log waits on: its request and how many commits it skips.
    pending: HashMap<K, (u64, u32)>,
    /// Moves on with every page that lands or log that goes, so a view knows to take its
    /// rows again.
    generation: u64,
    later_failure: LaterFailure,
}

impl<K: Copy + Eq + Hash> LogPages<K> {
    fn new(later_failure: LaterFailure) -> Self {
        Self {
            logs: HashMap::new(),
            pending: HashMap::new(),
            generation: 0,
            later_failure,
        }
    }

    /// The log as far as it was loaded, or why its first page failed.
    pub(in crate::app) fn log(&self, key: K) -> Option<&Result<GitLog, String>> {
        self.logs.get(&key)
    }

    pub(in crate::app) fn is_pending(&self, key: K) -> bool {
        self.pending.contains_key(&key)
    }

    pub(in crate::app) fn generation(&self) -> u64 {
        self.generation
    }

    /// Asks for `key`'s first page, which wins over a page on its way, or with `more` the
    /// next one when the log has more and none is on its way.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::app) fn request(
        &mut self,
        outbox: &mut Outbox,
        key: K,
        workspace_id: WorkspaceId,
        more: bool,
        start: LogStart,
        filter: LogFilter,
        repository: RelativePathBuf,
    ) {
        let (from, skip) = if more {
            let Some(Ok(log)) = self.logs.get(&key) else {
                return;
            };
            if !log.more || self.pending.contains_key(&key) {
                return;
            }
            (log.from.clone(), log.commits.len() as u32)
        } else {
            (Vec::new(), 0)
        };
        if let Some(request_id) = outbox.call(GitRequest::GetGitLog(GitLogRequest {
            workspace_id,
            from,
            start,
            filter,
            skip,
            limit: GIT_LOG_PAGE,
            repository,
        })) {
            self.pending.insert(key, (request_id, skip));
        }
    }

    /// The log and the page it waits on go, as for another repository.
    pub(in crate::app) fn forget(&mut self, key: K) {
        self.logs.remove(&key);
        self.pending.remove(&key);
        self.generation += 1;
    }

    /// The page `request_id` answers, to the log waiting on it: which one that was, or the
    /// result back when no log waits on it.
    fn answered(
        &mut self,
        request_id: u64,
        result: Result<GitLog, String>,
    ) -> Result<K, Result<GitLog, String>> {
        let Some((key, skip)) = self
            .pending
            .iter()
            .find(|(_, (pending, _))| *pending == request_id)
            .map(|(key, (_, skip))| (*key, *skip))
        else {
            return Err(result);
        };
        self.pending.remove(&key);
        self.generation += 1;
        let later_failure = self.later_failure;
        match (self.logs.get_mut(&key), result) {
            (Some(Ok(log)), Ok(page)) if skip > 0 && log.from == page.from => {
                log.commits.extend(page.commits);
                log.more = page.more;
            }
            (Some(Ok(log)), Err(_)) if skip > 0 => {
                if let LaterFailure::Ends = later_failure {
                    log.more = false;
                }
            }
            _ if skip > 0 => {}
            (shown, Ok(mut page)) => {
                // A walk from `HEAD` alone sends no refs; the tree keeps the last ones.
                if let Some(Ok(shown)) = shown
                    && page.refs.is_empty()
                {
                    page.refs = std::mem::take(&mut shown.refs);
                    page.user_email = shown.user_email.take();
                }
                self.logs.insert(key, Ok(page));
            }
            (_, Err(error)) => {
                self.logs.insert(key, Err(error));
            }
        }
        Ok(key)
    }

    fn clear(&mut self) {
        self.logs.clear();
        self.pending.clear();
        self.generation += 1;
    }

    fn retain(&mut self, keep: impl Fn(&K) -> bool) {
        self.logs.retain(|key, _| keep(key));
        self.pending.retain(|key, _| keep(key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(commit: &str, more: bool) -> Result<GitLog, String> {
        Ok(GitLog {
            from: vec!["tip".into()],
            commits: vec![condr_core::CommitSummary {
                id: commit.into(),
                ..Default::default()
            }],
            more,
            ..Default::default()
        })
    }

    #[test]
    fn a_log_page_goes_to_git_history_when_it_waits_on_it_and_else_to_a_git_graph() {
        let workspace = WorkspaceId::from_u64(1);
        let pane = PaneId::from_u64(2);
        let mut logs = DeviceGitLog::default();
        logs.history.pending.insert(workspace, (30, 0));
        logs.graph.pending.insert(pane, (31, 0));
        assert!(logs.log_answered(31, page("graph", false)));
        assert!(logs.graph.log(pane).is_some());
        assert!(
            logs.history.log(workspace).is_none(),
            "History still waits on its own"
        );
        assert!(logs.log_answered(30, page("history", false)));
        assert!(logs.history.log(workspace).is_some());
        assert!(!logs.log_answered(30, page("again", false)));
    }

    #[test]
    fn a_later_page_extends_its_log_and_a_failed_one_ends_only_a_scrolling_list() {
        let (workspace, pane) = (WorkspaceId::from_u64(1), PaneId::from_u64(2));
        let mut logs = DeviceGitLog::default();
        logs.history.pending.insert(workspace, (1, 0));
        logs.graph.pending.insert(pane, (2, 0));
        logs.log_answered(1, page("a", true));
        logs.log_answered(2, page("a", true));
        logs.history.pending.insert(workspace, (3, 1));
        logs.graph.pending.insert(pane, (4, 1));
        logs.log_answered(3, page("b", true));
        let history = logs.history.log(workspace).unwrap().as_ref().unwrap();
        assert_eq!(history.commits.len(), 2);

        logs.history.pending.insert(workspace, (5, 2));
        logs.log_answered(5, Err("gone".into()));
        logs.log_answered(4, Err("gone".into()));
        assert!(logs.history.log(workspace).unwrap().as_ref().unwrap().more);
        assert!(!logs.graph.log(pane).unwrap().as_ref().unwrap().more);
    }

    #[test]
    fn a_pane_that_shows_no_git_graph_drops_its_page_on_the_way() {
        let (workspace, pane) = (WorkspaceId::from_u64(1), PaneId::from_u64(2));
        let mut logs = DeviceGitLog::default();
        logs.graph.pending.insert(pane, (7, 0));
        logs.retain(&HashSet::from([workspace]), |_| false);
        assert!(!logs.log_answered(7, page("late", false)));
        assert!(logs.graph.log(pane).is_none());
    }

    #[test]
    fn commits_take_only_the_latest_answer() {
        let mut logs = DeviceGitLog::default();
        let slot = (WorkspaceId::from_u64(1), "abc".to_owned());
        logs.commits.asked(slot.clone(), 50);
        logs.commits.asked(slot.clone(), 51);
        assert!(!logs.commit_answered(slot.clone(), 50, Err("old".into())));
        assert!(logs.commit_answered(slot.clone(), 51, Err("new".into())));
        logs.retain(&HashSet::new(), |_| true);
        assert!(logs.commit(&slot).is_none());
    }
}
