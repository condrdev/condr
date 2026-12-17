//! Managed Worktrees on the wire (ADR 0084, 0085, 0087): a new one's setup and folder, and
//! what removing one would do.

use super::session::MAX_LOG_REFS;
use super::*;
use crate::protocol::RemovalPreview;
use crate::protocol::calls::{self as domain, CallPayload};

/// Unspecified and any value this build does not know are `IfApproved`: a declared setup
/// never runs without the person's approval (ADR 0084). `command` is what the person saw.
pub(super) fn decode_worktree_setup(raw: i32, command: Option<String>) -> crate::WorktreeSetup {
    use crate::WorktreeSetup;
    match super::WorktreeSetup::try_from(raw) {
        Ok(super::WorktreeSetup::Run) => WorktreeSetup::Run(command),
        Ok(super::WorktreeSetup::Skip) => WorktreeSetup::Skip,
        _ => WorktreeSetup::IfApproved,
    }
}

pub(super) fn encode_worktree_folder(
    folder: &crate::WorktreeFolder,
) -> Result<super::WorktreeFolder, String> {
    Ok(super::WorktreeFolder {
        location: path_text(&folder.location)?,
        name: folder.name.clone(),
    })
}

pub(super) fn decode_worktree_folder(folder: super::WorktreeFolder) -> crate::WorktreeFolder {
    crate::WorktreeFolder {
        location: PathBuf::from(folder.location),
        name: folder.name,
    }
}

/// The setup's wire value and, for `Run`, the setup the person saw.
pub(super) fn encode_worktree_setup(setup: &crate::WorktreeSetup) -> (i32, Option<String>) {
    use crate::WorktreeSetup;
    let (value, command) = match setup {
        WorktreeSetup::IfApproved => (super::WorktreeSetup::IfApproved, None),
        WorktreeSetup::Run(command) => (super::WorktreeSetup::Run, command.clone()),
        WorktreeSetup::Skip => (super::WorktreeSetup::Skip, None),
    };
    (value as i32, command)
}

pub(super) fn encode_removal_preview(
    preview: &RemovalPreview,
) -> Result<super::WorktreeRemoval, String> {
    Ok(super::WorktreeRemoval {
        root_directory: path_text(&preview.root_directory)?,
        branch: preview.branch.clone(),
        unmerged: preview.unmerged,
        changes: preview.changes.clone(),
        change_count: preview.change_count,
        teardown: preview.teardown.clone(),
        teardown_approved: preview.teardown_approved,
    })
}

pub(super) fn decode_removal_preview(
    preview: super::WorktreeRemoval,
) -> WireResult<RemovalPreview> {
    bounded(preview.changes.len(), MAX_LOG_REFS, "changes")?;
    Ok(RemovalPreview {
        root_directory: PathBuf::from(preview.root_directory),
        branch: preview.branch,
        unmerged: preview.unmerged,
        changes: preview.changes,
        change_count: preview.change_count,
        teardown: preview.teardown,
        teardown_approved: preview.teardown_approved,
    })
}

// `WorktreeService`'s messages (ADR 0104). A query's `server_id`, `session_id` and
// `request_id`, and a setup status's `request_id` and `workspace_id`, belong to their flat
// members, compat(0.3.3): a Call carries its own.

impl CallPayload for domain::WorkspaceQuery {
    type Wire = WorkspaceQuery;

    fn to_wire(&self) -> Result<WorkspaceQuery, String> {
        Ok(WorkspaceQuery {
            workspace_id: self.workspace_id.as_u64(),
            ..Default::default()
        })
    }

    fn from_wire(m: WorkspaceQuery) -> WireResult<Self> {
        Ok(Self {
            workspace_id: workspace(m.workspace_id),
        })
    }
}

impl CallPayload for domain::WorktreeSetupStatus {
    type Wire = WorktreeSetupStatus;

    fn to_wire(&self) -> Result<WorktreeSetupStatus, String> {
        Ok(WorktreeSetupStatus {
            status: self.clone(),
            ..Default::default()
        })
    }

    fn from_wire(wire: WorktreeSetupStatus) -> WireResult<Self> {
        Ok(wire.status)
    }
}

impl CallPayload for RemovalPreview {
    type Wire = WorktreeRemoval;

    fn to_wire(&self) -> Result<WorktreeRemoval, String> {
        encode_removal_preview(self)
    }

    fn from_wire(wire: WorktreeRemoval) -> WireResult<Self> {
        decode_removal_preview(wire)
    }
}
