//! Managed Worktrees on the wire (ADR 0084, 0085, 0087): a new one's setup and folder, and
//! what removing one would do.

use super::session::MAX_LOG_REFS;
use super::*;
use crate::protocol::RemovalPreview;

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
