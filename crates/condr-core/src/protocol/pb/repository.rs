//! Repository Settings on the wire (ADR 0086, 0088): a repository's `condr.toml` and
//! `.worktreeinclude`, and its run configurations.

use super::session::MAX_LOG_REFS;
use super::*;
use crate::RunConfiguration;
use crate::protocol::calls::{self as domain, CallPayload};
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

// `RepositoryService`'s messages (ADR 0104). A request's `server_id`, `session_id` and
// `request_id` belong to its flat member, compat(0.3.3): a Call carries its own.

impl CallPayload for domain::SaveRepositorySettings {
    type Wire = SaveRepositorySettings;

    fn to_wire(&self) -> Result<SaveRepositorySettings, String> {
        Ok(SaveRepositorySettings {
            workspace_id: self.workspace_id.as_u64(),
            setup: self.setup.clone(),
            teardown: self.teardown.clone(),
            include: self.include.clone(),
            ..Default::default()
        })
    }

    fn from_wire(m: SaveRepositorySettings) -> WireResult<Self> {
        Ok(Self {
            workspace_id: workspace(m.workspace_id),
            setup: m.setup,
            teardown: m.teardown,
            include: m.include,
        })
    }
}

impl CallPayload for domain::SaveRunConfigurations {
    type Wire = SaveRunConfigurations;

    fn to_wire(&self) -> Result<SaveRunConfigurations, String> {
        Ok(SaveRunConfigurations {
            workspace_id: self.workspace_id.as_u64(),
            configurations: encode_run_configurations(&self.configurations),
            renamed: encode_renames(&self.renamed),
            ..Default::default()
        })
    }

    fn from_wire(m: SaveRunConfigurations) -> WireResult<Self> {
        Ok(Self {
            workspace_id: workspace(m.workspace_id),
            configurations: decode_run_configurations(m.configurations)?,
            renamed: decode_renames(m.renamed)?,
        })
    }
}

impl CallPayload for RepositorySettings {
    type Wire = super::RepositorySettings;

    fn to_wire(&self) -> Result<super::RepositorySettings, String> {
        encode_repository_settings(self)
    }

    fn from_wire(wire: super::RepositorySettings) -> WireResult<Self> {
        decode_repository_settings(wire)
    }
}
