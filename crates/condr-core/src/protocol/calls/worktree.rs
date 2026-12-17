//! `WorktreeService`'s requests (ADR 0084, ADR 0085): a Managed Worktree's setup and what
//! removing it would do.

use crate::WorkspaceId;

/// A question about one Workspace that names nothing else.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorkspaceQuery {
    pub workspace_id: WorkspaceId,
}
