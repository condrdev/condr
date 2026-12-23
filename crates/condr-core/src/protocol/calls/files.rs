//! `FilesService`'s requests and responses (ADR 0018, ADR 0045): a Workspace's files, and
//! the directories of the Server's machine.

use super::{Failure, kind};
use crate::{FileMutation, FileMutationResult, WorkspaceId};
use relative_path::RelativePathBuf;
use std::path::PathBuf;

/// One level of a Workspace's tree, or one file, by its path.
#[derive(Clone, Debug, PartialEq)]
pub struct PathRequest {
    pub workspace_id: WorkspaceId,
    /// Relative to the Workspace root; empty for the root itself.
    pub path: RelativePathBuf,
}

/// Writes a file, or creates, renames or deletes an entry (ADR 0045).
#[derive(Clone, Debug, PartialEq)]
pub struct FileMutationRequest {
    pub workspace_id: WorkspaceId,
    pub mutation: FileMutation,
}

/// What a mutation that did what it asked answers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileMutationDone {
    /// For a write, the version of the bytes written.
    pub version: Option<u64>,
}

/// The subdirectories of an absolute path on the Server's machine, a leading `~` standing
/// for the home directory, or of the home directory itself when `path` is empty.
#[derive(Clone, Debug, PartialEq)]
pub struct BrowseDirectory {
    pub path: PathBuf,
}

/// Rescans a Workspace's files and Git status now, as its watcher would (ADR 0046);
/// answered once the scan ends, after its `WorkspaceFilesChanged`. A Server up to 0.3.5
/// answers before it scans, compat(0.3.5).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RefreshWorkspace {
    pub workspace_id: WorkspaceId,
}

/// What a write whose file changed under it says to people; the GUI asks its own question.
const CONFLICT: &str = "the file no longer has the version the write started from";

/// A mutation's result as `MutateFile` answers it: a conflict, a refused name and a
/// failure are each a kind.
impl From<FileMutationResult> for Result<FileMutationDone, Failure> {
    fn from(result: FileMutationResult) -> Self {
        match result {
            FileMutationResult::Done { version } => Ok(FileMutationDone { version }),
            FileMutationResult::Conflict => Err(Failure::new(kind::CONFLICT, CONFLICT)),
            FileMutationResult::Invalid(message) => Err(Failure::new(kind::INVALID_NAME, message)),
            FileMutationResult::Failed(message) => Err(Failure::new(kind::IO, message)),
        }
    }
}

/// `MutateFile`'s answer as the one result the Preview Pane and the Files view take; any
/// other kind, an unknown Workspace or a stopping Server, failed it.
impl From<Result<FileMutationDone, Failure>> for FileMutationResult {
    fn from(outcome: Result<FileMutationDone, Failure>) -> Self {
        match outcome {
            Ok(FileMutationDone { version }) => Self::Done { version },
            Err(failure) if failure.is(kind::CONFLICT) => Self::Conflict,
            Err(failure) if failure.is(kind::INVALID_NAME) => Self::Invalid(failure.message),
            Err(failure) => Self::Failed(failure.message),
        }
    }
}
