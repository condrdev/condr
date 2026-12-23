//! The Files sidebar's and the Preview Pane's requests (ADR 0018, ADR 0045, ADR 0046):
//! listings, reads and writes under a Workspace's root, and the Root Directory chooser's
//! look at the Server's own machine. Each reads or writes the disk, which may be a slow
//! or hung mount, so each runs off the connection's loop.

use super::workspace_git::requests::holding;
use super::*;
use condr_core::protocol::{
    BrowseDirectory, Failure, FileMutationDone, FileMutationRequest, FilesCall, PathRequest,
    RefreshWorkspace, Respond, kind,
};
use condr_core::{BrowsedDirectory, DirectoryListing, FileContent};

/// `FilesService` (ADR 0104).
pub(super) fn serve(requester: &Requester, call: FilesCall) -> bool {
    match call {
        FilesCall::ListDirectory(request, respond) => list_directory(requester, request, respond),
        FilesCall::ReadFile(request, respond) => read_file(requester, request, respond),
        FilesCall::MutateFile(request, respond) => mutate_file(requester, request, respond),
        FilesCall::BrowseDirectory(request, respond) => {
            browse_directory(requester, request, respond)
        }
        FilesCall::RefreshWorkspace(request, respond) => {
            refresh_workspace(requester, request, respond)
        }
    }
}

/// The disk refused a read.
fn io(message: String) -> Failure {
    Failure::new(kind::IO, message)
}

/// `ListDirectory`: one level of a Workspace's tree, dimmed by the ignore rules of the
/// repository the directory is in, if any (ADR 0073).
fn list_directory(
    requester: &Requester,
    request: PathRequest,
    respond: Respond<DirectoryListing>,
) -> bool {
    let PathRequest { workspace_id, path } = request;
    let (root, repository) = {
        let state = requester.state.lock().or_abort();
        let root = checked_root(&state, workspace_id);
        let repository = (root.as_ref().ok())
            .and(holding(&state, workspace_id, &path))
            .map(|git| git.repository.clone());
        (root, repository)
    };
    #[cfg(test)]
    let state = Arc::clone(&requester.state);
    requester.off_loop_call(Shutdown::Abandons, respond, move || {
        #[cfg(test)]
        RuntimeState::panic_if_injected(&state, "list-directory", workspace_id.as_u64());
        #[cfg(test)]
        RuntimeState::hold_if_injected(&state, "list-directory", workspace_id.as_u64());
        let root = root.map_err(unknown_workspace)?;
        let mut listing = condr_core::list_directory(&root, &path).map_err(io)?;
        if let Some(repository) = repository {
            repository.mark_ignored(&path, &mut listing);
        }
        Ok(listing)
    })
}

/// `ReadFile`: one file for the Preview Pane.
fn read_file(requester: &Requester, request: PathRequest, respond: Respond<FileContent>) -> bool {
    let PathRequest { workspace_id, path } = request;
    let root = workspace_root(&requester.state, workspace_id);
    #[cfg(test)]
    let state = Arc::clone(&requester.state);
    requester.off_loop_call(Shutdown::Abandons, respond, move || {
        #[cfg(test)]
        RuntimeState::panic_if_injected(&state, "read-file", workspace_id.as_u64());
        condr_core::read_file(&root.map_err(unknown_workspace)?, &path).map_err(io)
    })
}

/// `MutateFile`: a write, or a new, renamed or deleted entry. A recursive delete can take
/// long; stopping waits for it, so a rename it records reaches the Snapshot (ADR 0053).
fn mutate_file(
    requester: &Requester,
    request: FileMutationRequest,
    respond: Respond<FileMutationDone>,
) -> bool {
    let FileMutationRequest {
        workspace_id,
        mutation,
    } = request;
    let state = Arc::clone(&requester.state);
    requester.off_loop_call(Shutdown::Waits, respond, move || {
        #[cfg(test)]
        RuntimeState::hold_if_injected(&state, "mutate-file", workspace_id.as_u64());
        let root = workspace_root(&state, workspace_id).map_err(unknown_workspace)?;
        let result = condr_core::mutate_file(&root, &mutation);
        files_mutated(&state, workspace_id, &mutation, &result);
        result.into()
    })
}

/// `BrowseDirectory`: the subdirectories of any path on the Server's machine, for choosing
/// a Root Directory.
fn browse_directory(
    requester: &Requester,
    request: BrowseDirectory,
    respond: Respond<BrowsedDirectory>,
) -> bool {
    requester.off_loop_call(Shutdown::Abandons, respond, move || {
        condr_core::browse_directory(&request.path).map_err(io)
    })
}

/// `RefreshWorkspace` (ADR 0046): the forced scan a file mutation asks for (ADR 0045), so
/// Files and Changes catch up with whatever the watcher missed; answered once it ends.
fn refresh_workspace(
    requester: &Requester,
    RefreshWorkspace { workspace_id }: RefreshWorkspace,
    respond: Respond<()>,
) -> bool {
    let asked = {
        let state = requester.state.lock().or_abort();
        checked_workspace(&state, workspace_id).map(|_| {
            let watcher = state.git_watcher.as_ref();
            watcher.map(|watcher| watcher.refresh_and_tell(workspace_id))
        })
    };
    let state = Arc::clone(&requester.state);
    requester.off_loop_call(Shutdown::Abandons, respond, move || {
        let told = asked.map_err(unknown_workspace)?;
        told.and_then(|outcome| outcome.recv().ok())
            .unwrap_or_else(|| {
                // It was never scanned: closed first, or nothing watches it.
                workspace_root(&state, workspace_id).map_err(unknown_workspace)?;
                let message = "the Workspace's files are not watched";
                Err(Failure::new(kind::UNAVAILABLE, message))
            })
    })
}

/// What every Client learns after a file mutation that may have changed the disk, even
/// partway: a rename moves the Preview Pane with its file, and a forced scan publishes
/// `WorkspaceFilesChanged` and Git status, since the watcher skips ignored paths.
pub(super) fn files_mutated(
    state: &Arc<Mutex<RuntimeState>>,
    workspace_id: WorkspaceId,
    mutation: &FileMutation,
    result: &FileMutationResult,
) {
    if matches!(
        result,
        FileMutationResult::Conflict | FileMutationResult::Invalid(_)
    ) {
        return;
    }
    let mut state = state.lock().or_abort();
    if let (FileMutation::Rename { from, to }, FileMutationResult::Done { .. }) = (mutation, result)
    {
        let mut candidate = state.session.clone();
        // A layout change that asks no Client to show it, and follows a file already
        // moved, so not through `Layouts`, which a stopping Server refuses.
        if candidate.follow_rename(workspace_id, from, to) {
            match commit_layout_candidate(&mut state, candidate, None, None) {
                Ok(effect) => state.publish_background(effect.event),
                Err(error) => tracing::warn!("the Preview Pane did not follow a rename: {error}"),
            }
        }
    }
    if let Some(watcher) = &state.git_watcher {
        watcher.refresh(workspace_id);
    }
}
