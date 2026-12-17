//! What a Device answered about its repositories' settings (ADR 0086): what Repository
//! Settings, the Run widget and New Worktree show for the repository each Workspace
//! follows, and the saves on their way.

use super::Fetched;
use crate::app::outbox::Outbox;
use condr_core::WorkspaceId;
use condr_core::protocol::{RepositoryRequest, RepositorySettings, WorkspaceQuery};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[derive(Default)]
pub(in crate::app) struct DeviceRepositories {
    settings: Fetched<WorkspaceId, Result<RepositorySettings, String>>,
    /// The saves on their way, by request, for the Workspace each names.
    saves: HashMap<u64, WorkspaceId>,
}

/// What an answer about a repository's settings was.
pub(in crate::app) enum RepositoryAnswer {
    /// What was asked for: whether it is the answer shown now.
    Read(bool),
    /// A save this Client sent: the repository it wrote, whose settings show now, or why
    /// it was refused.
    Saved(Result<PathBuf, String>),
}

impl DeviceRepositories {
    pub(in crate::app) fn settings(
        &self,
        workspace_id: WorkspaceId,
    ) -> Option<&Result<RepositorySettings, String>> {
        self.settings.get(&workspace_id)
    }

    /// Every answer kept, by the Workspace it was asked for.
    pub(in crate::app) fn answers(
        &self,
    ) -> impl Iterator<Item = (WorkspaceId, &Result<RepositorySettings, String>)> {
        self.settings
            .keys()
            .filter_map(|id| Some((*id, self.settings.get(id)?)))
    }

    pub(in crate::app) fn is_pending(&self, workspace_id: WorkspaceId) -> bool {
        self.settings.is_pending(&workspace_id)
    }

    pub(in crate::app) fn wants(&self, workspace_id: WorkspaceId) -> bool {
        self.settings.wants(&workspace_id)
    }

    /// Asks what the repository `workspace_id` follows declares.
    pub(in crate::app) fn request(&mut self, outbox: &mut Outbox, workspace_id: WorkspaceId) {
        if let Some(request_id) =
            outbox.call(RepositoryRequest::GetRepositorySettings(WorkspaceQuery {
                workspace_id,
            }))
        {
            self.settings.asked(workspace_id, request_id);
        }
    }

    /// Sends a save, `SaveRepositorySettings` or `SaveRunConfigurations`, whose answer
    /// replaces what shows.
    pub(in crate::app) fn save(
        &mut self,
        outbox: &mut Outbox,
        workspace_id: WorkspaceId,
        request: RepositoryRequest,
    ) {
        if let Some(request_id) = outbox.call(request) {
            self.saves.insert(request_id, workspace_id);
        }
    }

    /// The saves still on their way.
    pub(in crate::app) fn saves_waiting(&self) -> usize {
        self.saves.len()
    }

    /// `settings` show for `workspace_id`, whatever it waited on: a save answered them.
    pub(in crate::app) fn replace(
        &mut self,
        workspace_id: WorkspaceId,
        settings: RepositorySettings,
    ) {
        self.settings.replace(workspace_id, Ok(settings));
    }

    pub(in crate::app) fn answered(
        &mut self,
        request_id: u64,
        workspace_id: WorkspaceId,
        result: Result<RepositorySettings, String>,
    ) -> RepositoryAnswer {
        if self.saves.remove(&request_id).is_none() {
            return RepositoryAnswer::Read(self.settings.land(workspace_id, request_id, result));
        }
        RepositoryAnswer::Saved(result.map(|settings| {
            let repository = settings.repository.clone();
            self.replace(workspace_id, settings);
            repository
        }))
    }

    pub(in crate::app) fn connection_closed(&mut self) {
        self.settings.clear_pending();
        self.saves.clear();
    }

    /// A Bootstrap replaced the structure: every answer goes, to be asked again.
    pub(in crate::app) fn bootstrapped(&mut self) {
        self.settings.clear();
        self.saves.clear();
    }

    pub(in crate::app) fn retain(&mut self, live: &HashSet<WorkspaceId>) {
        self.settings.retain(|id| live.contains(id));
    }

    /// A save that is on its way, as if it had been sent as `request_id`.
    #[cfg(test)]
    pub(in crate::app) fn saving(&mut self, request_id: u64, workspace_id: WorkspaceId) {
        self.saves.insert(request_id, workspace_id);
    }
}
