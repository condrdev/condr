//! Repository Settings on the wire (ADR 0086, 0088): a repository's `condr.toml` and
//! `.worktreeinclude`, and its run configurations.

use super::session::MAX_LOG_REFS;
use super::*;
use crate::RunConfiguration;
use crate::protocol::{RepositorySettings, RunEntry};

pub(super) fn encode_run_configurations(
    configurations: &[RunConfiguration],
) -> Vec<super::RunConfiguration> {
    configurations
        .iter()
        .map(|configuration| super::RunConfiguration {
            name: configuration.name.clone(),
            command: configuration.command.clone(),
            parallel: configuration.parallel,
        })
        .collect()
}

pub(super) fn decode_run_configurations(
    configurations: Vec<super::RunConfiguration>,
) -> WireResult<Vec<RunConfiguration>> {
    bounded(configurations.len(), MAX_LOG_REFS, "run configurations")?;
    Ok(configurations
        .into_iter()
        .map(|configuration| RunConfiguration {
            name: configuration.name,
            command: configuration.command,
            parallel: configuration.parallel,
        })
        .collect())
}

pub(super) fn encode_renames(renamed: &[(String, String)]) -> Vec<RunRename> {
    renamed
        .iter()
        .map(|(from, to)| RunRename {
            from: from.clone(),
            to: to.clone(),
        })
        .collect()
}

pub(super) fn decode_renames(renamed: Vec<RunRename>) -> WireResult<Vec<(String, String)>> {
    bounded(renamed.len(), MAX_LOG_REFS, "renamed run configurations")?;
    Ok(renamed
        .into_iter()
        .map(|rename| (rename.from, rename.to))
        .collect())
}

pub(super) fn encode_repository_settings(
    settings: &RepositorySettings,
) -> Result<super::RepositorySettings, String> {
    Ok(super::RepositorySettings {
        repository: path_text(&settings.repository)?,
        setup: settings.setup.clone(),
        teardown: settings.teardown.clone(),
        include: settings.include.clone(),
        run: settings
            .run
            .iter()
            .map(|entry| super::RunEntry {
                name: entry.name.clone(),
                command: entry.command.clone(),
                approved: entry.approved,
                parallel: entry.parallel,
                runs: entry.runs.clone(),
            })
            .collect(),
        windows_overrides: settings.windows_overrides,
        setup_approved: settings.setup_approved,
        worktree_location: path_text(&settings.worktree_location)?,
        runs_setup: settings.runs_setup.clone(),
    })
}

pub(super) fn decode_repository_settings(
    settings: super::RepositorySettings,
) -> WireResult<RepositorySettings> {
    bounded(settings.run.len(), MAX_LOG_REFS, "run commands")?;
    Ok(RepositorySettings {
        repository: settings.repository.into(),
        setup: settings.setup,
        teardown: settings.teardown,
        include: settings.include,
        run: settings
            .run
            .into_iter()
            .map(|entry| RunEntry {
                name: entry.name,
                command: entry.command,
                approved: entry.approved,
                parallel: entry.parallel,
                runs: entry.runs,
            })
            .collect(),
        windows_overrides: settings.windows_overrides,
        setup_approved: settings.setup_approved,
        worktree_location: PathBuf::from(settings.worktree_location),
        runs_setup: settings.runs_setup,
    })
}
