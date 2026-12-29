//! Layout on the wire: the commands that change Workspaces, Tabs and Panes, and their
//! answers, `LayoutService`'s messages (ADR 0104).

use super::session::{optional_command_agent, pane_direction, split_direction};
use super::worktree::{
    decode_worktree_folder, decode_worktree_setup, encode_worktree_folder, encode_worktree_setup,
};
use super::*;
use crate::protocol::calls::{self as domain, CallPayload};
use crate::protocol::{LayoutCommand, LayoutResult};
use crate::{PaneId, TabId, Viewer, WorkspaceId};

impl TryFrom<&LayoutCommand> for super::LayoutCommand {
    type Error = String;

    fn try_from(command: &LayoutCommand) -> Result<Self, String> {
        use layout_command::Command;
        let workspace_target = |workspace_id: &WorkspaceId| WorkspaceTarget {
            workspace_id: workspace_id.as_u64(),
        };
        let tab_target = |tab_id: &TabId| TabTarget {
            tab_id: tab_id.as_u64(),
        };
        let pane_target = |pane_id: &PaneId| PaneTarget {
            pane_id: pane_id.as_u64(),
        };
        let direction =
            |direction: &crate::PaneDirection| super::PaneDirection::from(*direction) as i32;
        let command = match command {
            LayoutCommand::CreateWorkspace {
                root_directory,
                name,
            } => Command::CreateWorkspace(super::CreateWorkspace {
                root_directory: path_text(root_directory)?,
                name: name.clone(),
            }),
            LayoutCommand::CreateWorkspaceDirectory {
                parent_directory,
                directory_name,
                name,
                clone_url,
            } => Command::CreateWorkspaceDirectory(super::CreateWorkspaceDirectory {
                parent_directory: path_text(parent_directory)?,
                directory_name: directory_name.clone(),
                name: name.clone(),
                clone_url: clone_url.clone(),
            }),
            LayoutCommand::CreateWorktree {
                parent_workspace_id,
                branch,
                start,
                setup,
                folder,
                copy_include,
                chat,
            } => {
                let (setup, setup_command) = encode_worktree_setup(setup);
                Command::CreateWorktree(super::CreateWorktree {
                    parent_workspace_id: parent_workspace_id.as_u64(),
                    branch: branch.clone(),
                    start: start.clone(),
                    setup,
                    folder: folder.as_ref().map(encode_worktree_folder).transpose()?,
                    skip_include: !copy_include,
                    setup_command,
                    chat: chat.map_or(0, |agent| super::AgentKind::from(agent) as i32),
                })
            }
            LayoutCommand::RunCommand {
                workspace_id,
                name,
                command,
                approve,
                restart,
            } => Command::RunCommand(super::RunCommand {
                workspace_id: workspace_id.as_u64(),
                name: name.clone(),
                command: command.clone(),
                approve: *approve,
                restart: *restart,
            }),
            LayoutCommand::OpenWorktree {
                parent_workspace_id,
                root_directory,
            } => Command::OpenWorktree(super::OpenWorktree {
                parent_workspace_id: parent_workspace_id.as_u64(),
                root_directory: path_text(root_directory)?,
            }),
            // compat(0.3.0): a 0.3.0 Server knows only the plain form, which it still gets
            // when it says all there is to say (ADR 0085). Delete this arm, always sending
            // `remove_worktree_as`, once 0.3.0 no longer updates in place.
            LayoutCommand::RemoveWorktree {
                workspace_id,
                force: false,
                delete_branch: false,
                teardown: crate::protocol::WorktreeTeardown::IfApproved,
            } => Command::RemoveWorktree(workspace_target(workspace_id)),
            LayoutCommand::RemoveWorktree {
                workspace_id,
                force,
                delete_branch,
                teardown,
            } => {
                let (teardown, teardown_command) = encode_worktree_teardown(teardown);
                Command::RemoveWorktreeAs(super::RemoveWorktree {
                    workspace_id: workspace_id.as_u64(),
                    force: *force,
                    delete_branch: *delete_branch,
                    teardown,
                    teardown_command,
                })
            }
            LayoutCommand::CreateTab {
                workspace_id,
                name,
                cwd_from,
            } => Command::CreateTab(super::CreateTab {
                workspace_id: workspace_id.as_u64(),
                name: name.clone(),
                cwd_from: cwd_from.map(PaneId::as_u64),
            }),
            LayoutCommand::RenameWorkspace { workspace_id, name } => {
                Command::RenameWorkspace(super::RenameWorkspace {
                    workspace_id: workspace_id.as_u64(),
                    name: name.clone(),
                })
            }
            LayoutCommand::RenameTab { tab_id, name } => Command::RenameTab(super::RenameTab {
                tab_id: tab_id.as_u64(),
                name: name.clone(),
            }),
            LayoutCommand::ActivateWorkspace { workspace_id } => {
                Command::ActivateWorkspace(workspace_target(workspace_id))
            }
            LayoutCommand::ActivateTab { tab_id } => Command::ActivateTab(tab_target(tab_id)),
            LayoutCommand::MoveWorkspace {
                workspace_id,
                target_index,
                pinned,
            } => Command::MoveWorkspace(super::MoveWorkspace {
                workspace_id: workspace_id.as_u64(),
                target_index: *target_index,
                pinned: *pinned,
            }),
            LayoutCommand::PinWorkspace {
                workspace_id,
                pinned,
            } => Command::PinWorkspace(super::PinWorkspace {
                workspace_id: workspace_id.as_u64(),
                pinned: *pinned,
            }),
            LayoutCommand::RenamePane { pane_id, name } => Command::RenamePane(super::RenamePane {
                pane_id: pane_id.as_u64(),
                name: name.clone(),
            }),
            LayoutCommand::PinPane { pane_id, pinned } => Command::PinPane(super::PinPane {
                pane_id: pane_id.as_u64(),
                pinned: *pinned,
            }),
            LayoutCommand::MoveTab {
                tab_id,
                target_index,
            } => Command::MoveTab(super::MoveTab {
                tab_id: tab_id.as_u64(),
                target_index: *target_index,
            }),
            LayoutCommand::SplitPane {
                pane_id,
                direction,
                focus,
            } => Command::SplitPane(super::SplitPane {
                pane_id: pane_id.as_u64(),
                direction: super::SplitDirection::from(*direction) as i32,
                focus: *focus,
            }),
            LayoutCommand::FocusPane { pane_id } => Command::FocusPane(pane_target(pane_id)),
            LayoutCommand::FocusPaneDirection {
                pane_id,
                direction: target,
            } => Command::FocusPaneDirection(PaneInDirection {
                pane_id: pane_id.as_u64(),
                direction: direction(target),
            }),
            LayoutCommand::ResizePane {
                pane_id,
                direction: target,
                amount,
            } => Command::ResizePane(super::ResizePane {
                pane_id: pane_id.as_u64(),
                direction: direction(target),
                amount: *amount,
            }),
            LayoutCommand::SetSplitRatios { tab_id, ratios } => {
                Command::SetSplitRatios(super::SetSplitRatios {
                    tab_id: tab_id.as_u64(),
                    ratios: ratios.clone(),
                })
            }
            LayoutCommand::SwapPane {
                pane_id,
                direction: target,
            } => Command::SwapPane(PaneInDirection {
                pane_id: pane_id.as_u64(),
                direction: direction(target),
            }),
            LayoutCommand::SwapPanes { pane_id, other } => Command::SwapPanes(super::SwapPanes {
                pane_id: pane_id.as_u64(),
                other: other.as_u64(),
            }),
            LayoutCommand::MovePane {
                pane_id,
                target_pane_id,
                side,
            } => Command::MovePane(super::MovePane {
                pane_id: pane_id.as_u64(),
                target_pane_id: target_pane_id.as_u64(),
                side: direction(side),
            }),
            LayoutCommand::TogglePaneZoom { pane_id } => {
                Command::TogglePaneZoom(pane_target(pane_id))
            }
            LayoutCommand::ClosePane { pane_id } => Command::ClosePane(pane_target(pane_id)),
            LayoutCommand::CloseTab { tab_id } => Command::CloseTab(tab_target(tab_id)),
            LayoutCommand::CloseWorkspace { workspace_id } => {
                Command::CloseWorkspace(workspace_target(workspace_id))
            }
            LayoutCommand::ShowViewer {
                workspace_id,
                viewer,
            } => Command::ShowViewer(super::ShowViewer {
                workspace_id: workspace_id.as_u64(),
                viewer: Some(match viewer {
                    Viewer::Diff { path } => show_viewer::Viewer::Diff(super::ViewerPath {
                        path: path.to_string(),
                    }),
                    Viewer::File { path } => show_viewer::Viewer::File(super::ViewerPath {
                        path: path.to_string(),
                    }),
                    Viewer::GitGraph => show_viewer::Viewer::GitGraph(super::Empty {}),
                    Viewer::TeamLog => show_viewer::Viewer::TeamLog(super::Empty {}),
                }),
            }),
            LayoutCommand::MoveTabInto {
                tab_id,
                target_pane_id,
                side,
            } => Command::MoveTabInto(super::MoveTabInto {
                tab_id: tab_id.as_u64(),
                target_pane_id: target_pane_id.as_u64(),
                side: direction(side),
            }),
            LayoutCommand::MovePaneToNewTab { pane_id } => {
                Command::MovePaneToNewTab(pane_target(pane_id))
            }
            LayoutCommand::MoveTabBeside {
                tab_id,
                other_tab_id,
                side,
            } => Command::MoveTabBeside(super::MoveTabBeside {
                tab_id: tab_id.as_u64(),
                other_tab_id: other_tab_id.as_u64(),
                side: direction(side),
            }),
        };
        Ok(Self {
            command: Some(command),
        })
    }
}

impl TryFrom<super::LayoutCommand> for LayoutCommand {
    type Error = WireError;

    fn try_from(command: super::LayoutCommand) -> WireResult<Self> {
        use layout_command::Command;
        Ok(match member(command.command)? {
            Command::CreateWorkspace(create) => Self::CreateWorkspace {
                root_directory: PathBuf::from(create.root_directory),
                name: create.name,
            },
            Command::CreateWorkspaceDirectory(create) => Self::CreateWorkspaceDirectory {
                parent_directory: PathBuf::from(create.parent_directory),
                directory_name: create.directory_name,
                name: create.name,
                clone_url: create.clone_url,
            },
            Command::CreateWorktree(create) => Self::CreateWorktree {
                parent_workspace_id: workspace(create.parent_workspace_id),
                branch: create.branch,
                start: create.start,
                setup: decode_worktree_setup(create.setup, create.setup_command),
                folder: create.folder.map(decode_worktree_folder),
                copy_include: !create.skip_include,
                chat: optional_command_agent(create.chat)?,
            },
            Command::RunCommand(run) => Self::RunCommand {
                workspace_id: workspace(run.workspace_id),
                name: run.name,
                command: run.command,
                approve: run.approve,
                restart: run.restart,
            },
            Command::OpenWorktree(open) => Self::OpenWorktree {
                parent_workspace_id: workspace(open.parent_workspace_id),
                root_directory: PathBuf::from(open.root_directory),
            },
            Command::RemoveWorktreeAs(remove) => Self::RemoveWorktree {
                workspace_id: workspace(remove.workspace_id),
                force: remove.force,
                delete_branch: remove.delete_branch,
                teardown: decode_worktree_teardown(remove.teardown, remove.teardown_command),
            },
            // compat(0.3.0): what a 0.3.0 Client sends; delete it, and reserve the field,
            // with the plain encoding above (ADR 0085).
            Command::RemoveWorktree(target) => Self::RemoveWorktree {
                workspace_id: workspace(target.workspace_id),
                force: false,
                delete_branch: false,
                teardown: crate::protocol::WorktreeTeardown::IfApproved,
            },
            Command::CreateTab(create) => Self::CreateTab {
                workspace_id: workspace(create.workspace_id),
                name: create.name,
                cwd_from: create.cwd_from.map(pane),
            },
            Command::RenameWorkspace(rename) => Self::RenameWorkspace {
                workspace_id: workspace(rename.workspace_id),
                name: rename.name,
            },
            Command::RenameTab(rename) => Self::RenameTab {
                tab_id: tab(rename.tab_id),
                name: rename.name,
            },
            Command::ActivateWorkspace(target) => Self::ActivateWorkspace {
                workspace_id: workspace(target.workspace_id),
            },
            Command::ActivateTab(target) => Self::ActivateTab {
                tab_id: tab(target.tab_id),
            },
            Command::MoveWorkspace(target) => Self::MoveWorkspace {
                workspace_id: workspace(target.workspace_id),
                target_index: target.target_index,
                pinned: target.pinned,
            },
            Command::PinWorkspace(pin) => Self::PinWorkspace {
                workspace_id: workspace(pin.workspace_id),
                pinned: pin.pinned,
            },
            Command::RenamePane(rename) => Self::RenamePane {
                pane_id: pane(rename.pane_id),
                name: rename.name,
            },
            Command::PinPane(pin) => Self::PinPane {
                pane_id: pane(pin.pane_id),
                pinned: pin.pinned,
            },
            Command::MoveTab(target) => Self::MoveTab {
                tab_id: tab(target.tab_id),
                target_index: target.target_index,
            },
            Command::SplitPane(split) => Self::SplitPane {
                pane_id: pane(split.pane_id),
                direction: split_direction(split.direction)?,
                focus: split.focus,
            },
            Command::FocusPane(target) => Self::FocusPane {
                pane_id: pane(target.pane_id),
            },
            Command::FocusPaneDirection(target) => Self::FocusPaneDirection {
                pane_id: pane(target.pane_id),
                direction: pane_direction(target.direction)?,
            },
            Command::ResizePane(resize) => Self::ResizePane {
                pane_id: pane(resize.pane_id),
                direction: pane_direction(resize.direction)?,
                amount: resize.amount,
            },
            Command::SetSplitRatios(ratios) => Self::SetSplitRatios {
                tab_id: tab(ratios.tab_id),
                ratios: ratios.ratios,
            },
            Command::SwapPane(target) => Self::SwapPane {
                pane_id: pane(target.pane_id),
                direction: pane_direction(target.direction)?,
            },
            Command::SwapPanes(swap) => Self::SwapPanes {
                pane_id: pane(swap.pane_id),
                other: pane(swap.other),
            },
            Command::MovePane(r#move) => Self::MovePane {
                pane_id: pane(r#move.pane_id),
                target_pane_id: pane(r#move.target_pane_id),
                side: pane_direction(r#move.side)?,
            },
            Command::TogglePaneZoom(target) => Self::TogglePaneZoom {
                pane_id: pane(target.pane_id),
            },
            Command::ClosePane(target) => Self::ClosePane {
                pane_id: pane(target.pane_id),
            },
            Command::CloseTab(target) => Self::CloseTab {
                tab_id: tab(target.tab_id),
            },
            Command::CloseWorkspace(target) => Self::CloseWorkspace {
                workspace_id: workspace(target.workspace_id),
            },
            Command::ShowViewer(show) => Self::ShowViewer {
                workspace_id: workspace(show.workspace_id),
                viewer: match member(show.viewer)? {
                    show_viewer::Viewer::Diff(diff) => Viewer::Diff {
                        path: relative_path(diff.path)?,
                    },
                    show_viewer::Viewer::File(file) => Viewer::File {
                        path: relative_path(file.path)?,
                    },
                    show_viewer::Viewer::GitGraph(_) => Viewer::GitGraph,
                    show_viewer::Viewer::TeamLog(_) => Viewer::TeamLog,
                },
            },
            Command::MoveTabInto(target) => Self::MoveTabInto {
                tab_id: tab(target.tab_id),
                target_pane_id: pane(target.target_pane_id),
                side: pane_direction(target.side)?,
            },
            Command::MovePaneToNewTab(target) => Self::MovePaneToNewTab {
                pane_id: pane(target.pane_id),
            },
            Command::MoveTabBeside(target) => Self::MoveTabBeside {
                tab_id: tab(target.tab_id),
                other_tab_id: tab(target.other_tab_id),
                side: pane_direction(target.side)?,
            },
        })
    }
}

impl From<&LayoutResult> for super::LayoutResult {
    fn from(result: &LayoutResult) -> Self {
        use layout_result::Result as Wire;
        Self {
            result: Some(match result {
                LayoutResult::Changed => Wire::Changed(Empty {}),
                LayoutResult::WorkspaceCreated {
                    workspace_id,
                    tab_id,
                    pane_id,
                } => Wire::WorkspaceCreated(super::WorkspaceCreated {
                    workspace_id: workspace_id.as_u64(),
                    tab_id: tab_id.as_u64(),
                    pane_id: pane_id.as_u64(),
                }),
                LayoutResult::TabCreated { tab_id, pane_id } => {
                    Wire::TabCreated(super::TabCreated {
                        tab_id: tab_id.as_u64(),
                        pane_id: pane_id.as_u64(),
                    })
                }
                LayoutResult::PaneCreated { pane_id } => Wire::PaneCreated(PaneTarget {
                    pane_id: pane_id.as_u64(),
                }),
                LayoutResult::WorkspaceOpened { workspace_id } => {
                    Wire::WorkspaceOpened(WorkspaceTarget {
                        workspace_id: workspace_id.as_u64(),
                    })
                }
                LayoutResult::ViewerShown { tab_id, pane_id } => {
                    Wire::ViewerShown(super::ViewerShown {
                        tab_id: tab_id.as_u64(),
                        pane_id: pane_id.as_u64(),
                    })
                }
            }),
        }
    }
}

impl TryFrom<super::LayoutResult> for LayoutResult {
    type Error = WireError;

    fn try_from(result: super::LayoutResult) -> WireResult<Self> {
        use layout_result::Result as Wire;
        Ok(match member(result.result)? {
            Wire::Changed(_) => Self::Changed,
            Wire::WorkspaceCreated(created) => Self::WorkspaceCreated {
                workspace_id: workspace(created.workspace_id),
                tab_id: tab(created.tab_id),
                pane_id: pane(created.pane_id),
            },
            Wire::TabCreated(created) => Self::TabCreated {
                tab_id: tab(created.tab_id),
                pane_id: pane(created.pane_id),
            },
            Wire::PaneCreated(target) => Self::PaneCreated {
                pane_id: pane(target.pane_id),
            },
            Wire::WorkspaceOpened(target) => Self::WorkspaceOpened {
                workspace_id: workspace(target.workspace_id),
            },
            Wire::ViewerShown(shown) => Self::ViewerShown {
                tab_id: tab(shown.tab_id),
                pane_id: pane(shown.pane_id),
            },
        })
    }
}

/// Unspecified and any value this build does not know are `IfApproved` (ADR 0085).
/// `command` is what the person saw.
fn decode_worktree_teardown(
    raw: i32,
    command: Option<String>,
) -> crate::protocol::WorktreeTeardown {
    use crate::protocol::WorktreeTeardown;
    match super::WorktreeTeardown::try_from(raw) {
        Ok(super::WorktreeTeardown::Run) => WorktreeTeardown::Run(command),
        Ok(super::WorktreeTeardown::Skip) => WorktreeTeardown::Skip,
        _ => WorktreeTeardown::IfApproved,
    }
}

/// The teardown's wire value and, for `Run`, the teardown the person saw.
fn encode_worktree_teardown(teardown: &crate::protocol::WorktreeTeardown) -> (i32, Option<String>) {
    use crate::protocol::WorktreeTeardown;
    let (value, command) = match teardown {
        WorktreeTeardown::IfApproved => (super::WorktreeTeardown::IfApproved, None),
        WorktreeTeardown::Run(command) => (super::WorktreeTeardown::Run, command.clone()),
        WorktreeTeardown::Skip => (super::WorktreeTeardown::Skip, None),
    };
    (value as i32, command)
}

/// Unspecified and any value this build does not know are `Other`.
pub(super) fn decode_layout_rejection(raw: i32) -> crate::protocol::LayoutRejection {
    match super::LayoutRejection::try_from(raw) {
        Ok(super::LayoutRejection::TeardownFailed) => {
            crate::protocol::LayoutRejection::TeardownFailed
        }
        _ => crate::protocol::LayoutRejection::Other,
    }
}

pub(super) fn encode_layout_rejection(kind: crate::protocol::LayoutRejection) -> i32 {
    (match kind {
        crate::protocol::LayoutRejection::Other => super::LayoutRejection::Unspecified,
        crate::protocol::LayoutRejection::TeardownFailed => super::LayoutRejection::TeardownFailed,
    }) as i32
}

impl CallPayload for LayoutCommand {
    type Wire = super::LayoutCommand;

    fn to_wire(&self) -> Result<super::LayoutCommand, String> {
        self.try_into()
    }

    fn from_wire(wire: super::LayoutCommand) -> WireResult<Self> {
        wire.try_into()
    }
}

impl CallPayload for domain::LayoutApplied {
    type Wire = LayoutApplied;

    fn to_wire(&self) -> Result<LayoutApplied, String> {
        Ok(LayoutApplied {
            sequence: self.sequence,
            result: Some((&self.result).into()),
            ..Default::default()
        })
    }

    fn from_wire(wire: LayoutApplied) -> WireResult<Self> {
        Ok(Self {
            sequence: wire.sequence,
            result: required(wire.result, "layout result")?.try_into()?,
        })
    }
}
