//! Repository Settings' requests (ADR 0086, ADR 0088): the `condr.toml` and include file
//! of the repository a Workspace follows, as written, and saving them, which approves the
//! commands as the person saw them. Each reads or writes the repository's files off the
//! connection's loop.

use super::*;

/// `RepositorySettings`.
pub(super) fn read(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    workspace_id: WorkspaceId,
) -> bool {
    let root = repository_root(&requester.state, server_id, session_id, workspace_id);
    let state = Arc::clone(&requester.state);
    in_order(
        requester,
        Shutdown::Abandons,
        request_id,
        workspace_id,
        move || repository_settings(&state, &condr_core::commands_root(&root?)),
    )
}

/// `SaveRepositorySettings`. Stopping waits for it, so the approvals it records are kept
/// (ADR 0053).
#[allow(clippy::too_many_arguments)]
pub(super) fn save(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    workspace_id: WorkspaceId,
    setup: Option<String>,
    teardown: Option<String>,
    include: Option<String>,
) -> bool {
    let root = repository_root(&requester.state, server_id, session_id, workspace_id);
    let state = Arc::clone(&requester.state);
    in_order(
        requester,
        Shutdown::Waits,
        request_id,
        workspace_id,
        move || {
            let root = condr_core::commands_root(&root?);
            save_repository_settings(
                &state,
                &root,
                setup.as_deref(),
                teardown.as_deref(),
                include.as_deref().unwrap_or_default(),
            )?;
            repository_settings(&state, &root)
        },
    )
}

/// `SaveRunConfigurations`, as [`save`].
#[allow(clippy::too_many_arguments)]
pub(super) fn save_run(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    workspace_id: WorkspaceId,
    configurations: Vec<condr_core::RunConfiguration>,
    renamed: Vec<(String, String)>,
) -> bool {
    let root = repository_root(&requester.state, server_id, session_id, workspace_id);
    let state = Arc::clone(&requester.state);
    in_order(
        requester,
        Shutdown::Waits,
        request_id,
        workspace_id,
        move || {
            let root = condr_core::commands_root(&root?);
            save_run_configurations(&state, &root, &configurations, &renamed)?;
            repository_settings(&state, &root)
        },
    )
}

/// Runs `work` off the loop with the repository files to itself and queues its answer
/// before letting them go ([`REPOSITORY_FILES`]). The files are taken outside
/// `answer_or_fail`, so a panic in `work` cannot poison them.
fn in_order(
    requester: &Requester,
    shutdown: Shutdown,
    request_id: u64,
    workspace_id: WorkspaceId,
    work: impl FnOnce() -> Result<condr_core::protocol::RepositorySettings, String> + Send + 'static,
) -> bool {
    let outbound = requester.outbound.clone();
    let answer = move |result| ServerMessage::RepositorySettings {
        request_id,
        workspace_id,
        result,
    };
    requester.off_loop(
        shutdown,
        move || {
            let _files = REPOSITORY_FILES.lock().or_abort();
            queue_message(&outbound, answer(answer_or_fail(work, Err)));
            None
        },
        move |error| Some(answer(Err(error))),
    )
}

/// The root of the Workspace whose repository the Workspace follows (ADR 0086), which
/// [`condr_core::commands_root`] takes to the repository's.
fn repository_root(
    state: &Arc<Mutex<RuntimeState>>,
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
) -> Result<PathBuf, String> {
    checked_workspace(
        &state.lock().or_abort(),
        server_id,
        session_id,
        workspace_id,
    )
    .map(|workspace| workspace.repository_root().to_path_buf())
}

/// A repository's settings are read or written, and answered, one request at a time, so
/// the answer a Client gets last has read every write before it, whichever thread ran
/// first; two saves from one Save and a read a file change asked for race otherwise.
static REPOSITORY_FILES: Mutex<()> = Mutex::new(());

/// What Repository Settings shows for the repository at `root` (ADR 0086).
fn repository_settings(
    state: &Arc<Mutex<RuntimeState>>,
    root: &std::path::Path,
) -> Result<condr_core::protocol::RepositorySettings, String> {
    let (declared, windows_overrides) = condr_core::RepositoryCommands::read_declared(root)?;
    let effective = condr_core::RepositoryCommands::read(root)?;
    let include = condr_core::read_include_file(root)
        .map_err(|error| format!("cannot read {}: {error}", condr_core::INCLUDE_FILE))?;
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
) -> Result<(), String> {
    condr_core::RepositoryCommands::write_worktree(root, setup, teardown)?;
    condr_core::write_include_file(root, include)
        .map_err(|error| format!("cannot write {}: {error}", condr_core::INCLUDE_FILE))?;
    let (declared, _) = condr_core::RepositoryCommands::read_declared(root)?;
    let effective = condr_core::RepositoryCommands::read(root)?;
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
) -> Result<(), String> {
    let mut names = std::collections::HashSet::new();
    for configuration in configurations {
        if configuration.name.trim().is_empty() || configuration.command.trim().is_empty() {
            return Err("a run configuration needs a name and a command".into());
        }
        if !names.insert(configuration.name.as_str()) {
            return Err(format!(
                "two run configurations are named {}",
                configuration.name
            ));
        }
    }
    condr_core::RepositoryCommands::write_run(root, configurations, renamed)?;
    let effective = condr_core::RepositoryCommands::read(root)?;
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
