//! `RepositoryService` (ADR 0086, ADR 0088, ADR 0104): the `condr.toml` and include file
//! of the repository a Workspace follows, as written, and saving them, which approves the
//! commands as the person saw them. Each reads or writes the repository's files off the
//! connection's loop.

use super::*;
use condr_core::protocol::{
    Failure, RepositoryCall, Respond, SaveRepositorySettings, SaveRunConfigurations,
    WorkspaceQuery, kind,
};

/// `RepositoryService` (ADR 0104).
pub(super) fn serve(requester: &Requester, call: RepositoryCall) -> bool {
    match call {
        RepositoryCall::GetRepositorySettings(request, respond) => {
            read(requester, request, respond)
        }
        RepositoryCall::SaveRepositorySettings(request, respond) => {
            save(requester, request, respond)
        }
        RepositoryCall::SaveRunConfigurations(request, respond) => {
            save_run(requester, request, respond)
        }
    }
}

/// A repository's file could not be read or written.
fn io(message: String) -> Failure {
    Failure::new(kind::IO, message)
}

/// `GetRepositorySettings`.
fn read(
    requester: &Requester,
    request: WorkspaceQuery,
    respond: Respond<condr_core::protocol::RepositorySettings>,
) -> bool {
    let root = repository_root(&requester.state, request.workspace_id);
    let state = Arc::clone(&requester.state);
    in_order(requester, Shutdown::Abandons, respond, move || {
        repository_settings(&state, &condr_core::commands_root(&root?))
    })
}

/// `SaveRepositorySettings`. Stopping waits for it, so the approvals it records are kept
/// (ADR 0053).
fn save(
    requester: &Requester,
    request: SaveRepositorySettings,
    respond: Respond<condr_core::protocol::RepositorySettings>,
) -> bool {
    let SaveRepositorySettings {
        workspace_id,
        setup,
        teardown,
        include,
    } = request;
    let root = repository_root(&requester.state, workspace_id);
    let state = Arc::clone(&requester.state);
    in_order(requester, Shutdown::Waits, respond, move || {
        let root = condr_core::commands_root(&root?);
        save_repository_settings(
            &state,
            &root,
            setup.as_deref(),
            teardown.as_deref(),
            include.as_deref().unwrap_or_default(),
        )?;
        repository_settings(&state, &root)
    })
}

/// `SaveRunConfigurations`, as [`save`].
fn save_run(
    requester: &Requester,
    request: SaveRunConfigurations,
    respond: Respond<condr_core::protocol::RepositorySettings>,
) -> bool {
    let SaveRunConfigurations {
        workspace_id,
        configurations,
        renamed,
    } = request;
    let root = repository_root(&requester.state, workspace_id);
    let state = Arc::clone(&requester.state);
    in_order(requester, Shutdown::Waits, respond, move || {
        let root = condr_core::commands_root(&root?);
        save_run_configurations(&state, &root, &configurations, &renamed)?;
        repository_settings(&state, &root)
    })
}

/// Runs `work` off the loop with the repository files to itself and answers before
/// letting them go ([`REPOSITORY_FILES`]). The files are taken outside `answer_or_fail`,
/// so a panic in `work` cannot poison them.
fn in_order(
    requester: &Requester,
    shutdown: Shutdown,
    respond: Respond<condr_core::protocol::RepositorySettings>,
    work: impl FnOnce() -> Result<condr_core::protocol::RepositorySettings, Failure> + Send + 'static,
) -> bool {
    requester.off_loop_respond(shutdown, respond, move |respond| {
        let _files = REPOSITORY_FILES.lock().or_abort();
        respond.answer(answer_or_fail(work, |_| Err(Failure::internal())));
    })
}

/// The root of the Workspace whose repository the Workspace follows (ADR 0086), which
/// [`condr_core::commands_root`] takes to the repository's.
fn repository_root(
    state: &Arc<Mutex<RuntimeState>>,
    workspace_id: WorkspaceId,
) -> Result<PathBuf, Failure> {
    checked_workspace(&state.lock().or_abort(), workspace_id)
        .map(|workspace| workspace.repository_root().to_path_buf())
        .map_err(unknown_workspace)
}

/// A repository's settings are read or written, and answered, one request at a time, so
/// the answer a Client gets last has read every write before it, whichever thread ran
/// first; two saves from one Save and a read a file change asked for race otherwise.
static REPOSITORY_FILES: Mutex<()> = Mutex::new(());

/// What Repository Settings shows for the repository at `root` (ADR 0086).
fn repository_settings(
    state: &Arc<Mutex<RuntimeState>>,
    root: &std::path::Path,
) -> Result<condr_core::protocol::RepositorySettings, Failure> {
    let (declared, windows_overrides) =
        condr_core::RepositoryCommands::read_declared(root).map_err(io)?;
    let effective = condr_core::RepositoryCommands::read(root).map_err(io)?;
    let include = condr_core::read_include_file(root)
        .map_err(|error| io(format!("cannot read {}: {error}", condr_core::INCLUDE_FILE)))?;
    let state = state.lock().or_abort();
    let approved = |key: Option<String>| key.is_some_and(|key| state.approvals.contains(&key));
    Ok(condr_core::protocol::RepositorySettings {
        repository: root.to_path_buf(),
        run: declared
            .run
            .iter()
            .map(|run| {
                let runs = effective
                    .run_configuration(&run.name)
                    .map_or_else(|| run.command.clone(), |runs| runs.command.clone());
                condr_core::protocol::RunEntry {
                    name: run.name.clone(),
                    command: run.command.clone(),
                    parallel: run.parallel,
                    approved: approved(effective.run_approval(root, &run.name)),
                    runs,
                }
            })
            .collect(),
        setup: declared.setup,
        teardown: declared.teardown,
        include,
        windows_overrides,
        setup_approved: approved(effective.setup_approval(root)),
        // The folder the Server's rule picks for a branch, less the branch's own.
        worktree_location: condr_core::worktree_destination(
            root,
            "worktree",
            state.worktree_root.as_deref(),
        )
        .parent()
        .map_or_else(|| root.to_path_buf(), std::path::Path::to_path_buf),
        runs_setup: effective.setup,
    })
}

/// Writes Repository Settings' fields into the repository at `root` and approves the
/// setup and the teardown as written, each on its own; not one a Windows override runs
/// instead of here, which the person did not see (ADR 0086).
fn save_repository_settings(
    state: &Arc<Mutex<RuntimeState>>,
    root: &std::path::Path,
    setup: Option<&str>,
    teardown: Option<&str>,
    include: &str,
) -> Result<(), Failure> {
    condr_core::RepositoryCommands::write_worktree(root, setup, teardown).map_err(io)?;
    condr_core::write_include_file(root, include).map_err(|error| {
        io(format!(
            "cannot write {}: {error}",
            condr_core::INCLUDE_FILE
        ))
    })?;
    let (declared, _) = condr_core::RepositoryCommands::read_declared(root).map_err(io)?;
    let effective = condr_core::RepositoryCommands::read(root).map_err(io)?;
    let mut state = state.lock().or_abort();
    if declared.setup == effective.setup
        && let Some(key) = effective.setup_approval(root)
    {
        state.approve(key);
    }
    if declared.teardown == effective.teardown
        && let Some(key) = effective.teardown_approval(root)
    {
        state.approve(key);
    }
    Ok(())
}

/// Writes the run configurations into the repository at `root` and approves each as
/// written; not one a Windows override runs instead of here, which the person did not
/// see (ADR 0088).
fn save_run_configurations(
    state: &Arc<Mutex<RuntimeState>>,
    root: &std::path::Path,
    configurations: &[condr_core::RunConfiguration],
    renamed: &[(String, String)],
) -> Result<(), Failure> {
    let mut names = std::collections::HashSet::new();
    for configuration in configurations {
        if configuration.name.trim().is_empty() || configuration.command.trim().is_empty() {
            return Err(Failure::new(
                kind::INVALID,
                "a run configuration needs a name and a command",
            ));
        }
        if !names.insert(configuration.name.as_str()) {
            return Err(Failure::new(
                kind::INVALID,
                format!("two run configurations are named {}", configuration.name),
            ));
        }
    }
    condr_core::RepositoryCommands::write_run(root, configurations, renamed).map_err(io)?;
    let effective = condr_core::RepositoryCommands::read(root).map_err(io)?;
    let mut state = state.lock().or_abort();
    for configuration in configurations {
        if effective
            .run_configuration(&configuration.name)
            .is_some_and(|runs| runs.command == configuration.command)
            && let Some(key) = effective.run_approval(root, &configuration.name)
        {
            state.approve(key);
        }
    }
    Ok(())
}

impl RuntimeState {
    /// Records `key` as approved, in the database too when there is one (ADR 0084).
    pub(super) fn approve(&mut self, key: String) {
        if let Some(tasks) = self.tasks.as_mut() {
            tasks.record_approval(&key);
        }
        self.approvals.insert(key);
    }
}
