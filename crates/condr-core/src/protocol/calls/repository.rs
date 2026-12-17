//! `RepositoryService`'s requests (ADR 0086, ADR 0088): saving the Repository Settings of
//! the repository a Workspace follows.

use crate::{RunConfiguration, WorkspaceId};

/// Writes Repository Settings' fields into that repository and approves the commands (ADR
/// 0086); a blank field removes its key or file.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveRepositorySettings {
    pub workspace_id: WorkspaceId,
    pub setup: Option<String>,
    pub teardown: Option<String>,
    pub include: Option<String>,
}

/// Writes the run configurations into that repository's `condr.toml` in this order and
/// approves them (ADR 0088); `renamed` is each (old, new) name.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveRunConfigurations {
    pub workspace_id: WorkspaceId,
    pub configurations: Vec<RunConfiguration>,
    pub renamed: Vec<(String, String)>,
}
