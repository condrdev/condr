//! The Files sidebar's and the Preview Pane's requests (ADR 0018, ADR 0045, ADR 0046):
//! listings, reads and writes under a Workspace's root, and the Root Directory chooser's
//! look at the Server's own machine. Each reads or writes the disk, which may be a slow
//! or hung mount, so each runs off the connection's loop.

use super::workspace_git::requests::holding;
use super::*;

/// `ListDirectory`: one level of a Workspace's tree, dimmed by the ignore rules of the
/// repository the directory is in, if any (ADR 0073).
pub(super) fn list_directory(
    requester: &Requester,
    refusal: WorkspaceRefusal,
    request_id: u64,
    workspace_id: WorkspaceId,
    path: RelativePathBuf,
) -> bool {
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
    requester.off_loop(
        Shutdown::Abandons,
        move || {
            #[cfg(test)]
            RuntimeState::panic_if_injected(&state, "list-directory", workspace_id.as_u64());
            #[cfg(test)]
            RuntimeState::hold_if_injected(&state, "list-directory", workspace_id.as_u64());
            let result = root.and_then(|root| {
                let mut listing = condr_core::list_directory(&root, &path)?;
                if let Some(repository) = repository {
                    repository.mark_ignored(&path, &mut listing);
                }
                Ok(listing)
            });
            ServerMessage::Directory {
                request_id,
                workspace_id,
                path,
                result,
            }
        },
        move |error| refusal.answer(error),
    )
}

/// `ReadFile`: one file for the Preview Pane.
pub(super) fn read_file(
    requester: &Requester,
    refusal: WorkspaceRefusal,
    request_id: u64,
    workspace_id: WorkspaceId,
    path: RelativePathBuf,
) -> bool {
    let root = workspace_root(&requester.state, workspace_id);
    #[cfg(test)]
    let state = Arc::clone(&requester.state);
    requester.off_loop(
        Shutdown::Abandons,
        move || {
            #[cfg(test)]
            RuntimeState::panic_if_injected(&state, "read-file", workspace_id.as_u64());
            let result = root.and_then(|root| condr_core::read_file(&root, &path));
            ServerMessage::FileContent {
                request_id,
                workspace_id,
                path,
                result,
            }
        },
        move |error| refusal.answer(error),
    )
}

/// `MutateFile`: a write, or a new, renamed or deleted entry. A recursive delete can take
/// long; stopping waits for it, so a rename it records reaches the Snapshot (ADR 0053).
pub(super) fn mutate_file(
    requester: &Requester,
    refusal: WorkspaceRefusal,
    request_id: u64,
    workspace_id: WorkspaceId,
    mutation: FileMutation,
) -> bool {
    let state = Arc::clone(&requester.state);
    let answer = move |result| ServerMessage::FileMutated {
        request_id,
        workspace_id,
        result,
    };
    requester.off_loop(
        Shutdown::Waits,
        move || {
            #[cfg(test)]
            RuntimeState::hold_if_injected(&state, "mutate-file", workspace_id.as_u64());
            answer(match workspace_root(&state, workspace_id) {
                Ok(root) => {
                    let result = condr_core::mutate_file(&root, &mutation);
                    files_mutated(&state, workspace_id, &mutation, &result);
                    result
                }
                Err(error) => FileMutationResult::Failed(error),
            })
        },
        move |error| refusal.answer(error),
    )
}

/// `BrowseDirectory`: the subdirectories of any path on the Server's machine, for choosing
/// a Root Directory.
pub(super) fn browse_directory(requester: &Requester, request_id: u64, path: PathBuf) -> bool {
    requester.off_loop(
        Shutdown::Abandons,
        move || ServerMessage::BrowsedDirectory {
            request_id,
            result: condr_core::browse_directory(&path),
        },
        move |error| ServerMessage::BrowsedDirectory {
            request_id,
            result: Err(error),
        },
    )
}

/// `RefreshWorkspace` (ADR 0046): the forced scan a file mutation asks for (ADR 0045), so
/// Files and Changes catch up with whatever the watcher missed.
pub(super) fn refresh_workspace(
    state: &Arc<Mutex<RuntimeState>>,
    workspace_id: WorkspaceId,
) -> Result<(), String> {
    workspace_root(state, workspace_id)?;
    if let Some(watcher) = &state.lock().or_abort().git_watcher {
        watcher.refresh(workspace_id);
    }
    Ok(())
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
