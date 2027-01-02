//! Changing a Device's Workspaces from the phone (ADR 0112), with the Calls the desktop
//! makes. A method that returns a `Result` waits for the Server's answer, so the app calls
//! it off its main thread; the others only send, and a refusal comes as [`Event::Error`].

use super::*;
use condr_core::protocol::{
    AgentRequest, AgentStart, BrowseDirectory, ChatOpen, ChatPlace, ChatRequest, FilesRequest,
    GitBranchesRequest, GitRequest, LayoutCommand, LayoutRequest, LayoutResult, RepositoryRequest,
    WorkspaceGitSnapshot, WorkspaceQuery, WorktreeRequest, WorktreeTeardown, kind,
};
use condr_core::{AgentKind, ChatInterface, WorkspaceId, WorktreeSetup, absolute_path};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long one start waits for the shell's prompt, and again for the Agent to report. The
/// second wait tells the phone nothing, and holds up the next start while an Agent asks
/// whether to trust its folder.
const AGENT_START_TIMEOUT_MS: u64 = 5_000;
/// How long a shell may take to its first prompt, as `condr agent start` gives it.
const SHELL_PATIENCE: Duration = Duration::from_secs(30);
/// How often an Agent asks whether it can start yet: its worktree's setup is done (ADR
/// 0084), and the Agent before it on this connection is up.
const START_POLL: Duration = Duration::from_millis(500);

/// An Agent CLI a Device can start.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AgentChoice {
    /// The stable id, as [`AgentView::kind`].
    pub kind: String,
    pub label: String,
    /// It has a Chat besides its terminal (ADR 0115), where its Device has any.
    #[uniffi(default = false)]
    pub chat: bool,
}

impl From<AgentKind> for AgentChoice {
    fn from(kind: AgentKind) -> Self {
        Self {
            kind: kind.id().to_owned(),
            label: kind.label().to_owned(),
            chat: matches!(kind.spec().chat, ChatInterface::Protocol(_)),
        }
    }
}

/// A directory on a Device, by its path there.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Folder {
    pub name: String,
    pub path: String,
}

/// A directory opened while choosing one.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FolderListing {
    pub path: String,
    pub parent: Option<String>,
    pub folders: Vec<Folder>,
    /// It holds more than the Server lists.
    pub truncated: bool,
}

/// Where a new Workspace goes (ADR 0059, ADR 0087).
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum NewWorkspace {
    Open {
        path: String,
    },
    Directory {
        parent: String,
        name: String,
    },
    Clone {
        url: String,
        parent: String,
        name: String,
    },
    /// A worktree of the repository Workspace `workspace`, on the new branch `branch` from
    /// `start`; `setup` is the setup shown, to approve and run, and none skips it.
    Worktree {
        workspace: u64,
        branch: String,
        start: Option<String>,
        setup: Option<String>,
    },
}

/// What New Worktree offers for a repository.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct WorktreeOptions {
    /// Local branches, then remote ones as the last fetch left them.
    pub branches: Vec<String>,
    /// The branch the repository's own Workspace is on.
    pub current: Option<String>,
    pub setup: Option<String>,
    pub setup_approved: bool,
}

/// What removing a Managed Worktree takes with it (ADR 0085).
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct WorktreeRemoval {
    pub folder: String,
    pub branch: Option<String>,
    /// Commits only the branch has; none without a base to compare with.
    pub unmerged: Option<u32>,
    /// The first uncommitted or untracked files, and how many there are.
    pub changes: Vec<String>,
    pub change_count: u32,
    pub teardown: Option<String>,
    pub teardown_approved: bool,
}

#[uniffi::export]
impl Companion {
    /// The fully supported Agents (ADR 0035) on the Device's PATH. A Server refuses to list
    /// them on a connection whose last Agent is still starting, up to
    /// `AGENT_START_TIMEOUT_MS`: they are then as last listed, which was to pick that one.
    pub fn agents_to_start(&self, address: String) -> Result<Vec<AgentChoice>, MobileError> {
        let Answer::ListAvailableAgents { outcome, .. } = self
            .shared
            .ask(&address, AgentRequest::ListAvailableAgents(()))?
        else {
            unreachable!("a request is answered by its own method");
        };
        let mut state = self.shared.lock();
        let Some(device) = state.devices.get_mut(&address) else {
            return Ok(Vec::new());
        };
        match outcome {
            Ok(installed) => {
                device.agents_to_start = AgentKind::ALL
                    .into_iter()
                    .filter(|kind| kind.spec().hooks().is_some())
                    .filter(|kind| installed.iter().any(|agent| agent.kind == *kind))
                    .map(Into::into)
                    .collect();
            }
            Err(failure) if failure.is(kind::AGENT_WAIT_PENDING) => {}
            Err(failure) => return Err(failure.into()),
        }
        Ok(device.agents_to_start.clone())
    }

    /// The directories that hold the Device's open Workspaces, where the next one most
    /// likely is too.
    pub fn places(&self, address: String) -> Vec<Folder> {
        let state = self.shared.lock();
        let mut places: Vec<Folder> = Vec::new();
        let session = state
            .devices
            .get(&address)
            .and_then(|device| device.model.session());
        for workspace in session.iter().flat_map(|session| session.workspaces()) {
            if workspace.worktree().is_some() {
                continue;
            }
            let root = workspace.root_directory().to_string_lossy();
            if let Some(path) = parent_directory(&root)
                && !places.iter().any(|place| place.path == path)
            {
                places.push(Folder {
                    name: directory_name(path).to_owned(),
                    path: path.to_owned(),
                });
            }
        }
        places
    }

    /// The directories in `path`, the home directory's when it is empty (ADR 0002).
    pub fn browse(&self, address: String, path: String) -> Result<FolderListing, MobileError> {
        let browsed = ask!(
            self.shared,
            &address,
            FilesRequest::BrowseDirectory(BrowseDirectory {
                path: PathBuf::from(path.trim()),
            })
        )?;
        Ok(FolderListing {
            folders: browsed
                .listing
                .entries
                .iter()
                .map(|entry| Folder {
                    path: absolute_path(&browsed.path, entry.name.as_str().as_ref())
                        .to_string_lossy()
                        .into_owned(),
                    name: entry.name.clone(),
                })
                .collect(),
            truncated: browsed.listing.truncated,
            parent: browsed
                .parent
                .map(|parent| parent.to_string_lossy().into_owned()),
            path: browsed.path.to_string_lossy().into_owned(),
        })
    }

    /// Makes the Workspace, starts `agent` in its first terminal, and returns that
    /// terminal's Pane; it does not wait for the Agent. A clone takes that terminal, so
    /// `agent` is not started in one. With `chat` the Pane becomes a Chat with `agent`
    /// instead, in a worktree once its setup has ended (ADR 0115).
    pub fn create_workspace(
        &self,
        address: String,
        place: NewWorkspace,
        agent: Option<String>,
        chat: bool,
    ) -> Result<u64, MobileError> {
        let cloning = matches!(place, NewWorkspace::Clone { .. });
        let in_worktree = matches!(place, NewWorkspace::Worktree { .. });
        let agent = agent.filter(|_| !cloning);
        let chat = agent
            .as_deref()
            .filter(|_| chat)
            .map(chats::agent_kind)
            .transpose()?;
        if chat.is_some() {
            self.shared.takes_chats(&address)?;
        }
        let command = match place {
            NewWorkspace::Open { path } => LayoutCommand::CreateWorkspace {
                root_directory: path.into(),
                name: None,
            },
            NewWorkspace::Directory { parent, name } => LayoutCommand::CreateWorkspaceDirectory {
                parent_directory: parent.into(),
                directory_name: name,
                name: None,
                clone_url: None,
            },
            NewWorkspace::Clone { url, parent, name } => LayoutCommand::CreateWorkspaceDirectory {
                parent_directory: parent.into(),
                directory_name: name,
                name: None,
                clone_url: Some(url.trim().to_owned()),
            },
            NewWorkspace::Worktree {
                workspace,
                branch,
                start,
                setup,
            } => {
                let parent_workspace_id = WorkspaceId::from_u64(workspace);
                self.shared
                    .fetch_start(&address, parent_workspace_id, start.as_deref())?;
                LayoutCommand::CreateWorktree {
                    parent_workspace_id,
                    branch,
                    start,
                    setup: match setup {
                        Some(shown) => WorktreeSetup::Run(Some(shown)),
                        None => WorktreeSetup::Skip,
                    },
                    folder: None,
                    copy_include: true,
                    chat,
                }
            }
        };
        let pane = self.shared.create(&address, command)?;
        match (chat, agent) {
            // The Server does it.
            (Some(_), _) if in_worktree => {}
            (Some(kind), _) => {
                // The Workspace is there whatever comes of it.
                let opening = ChatOpen::new(ChatPlace::InsteadOf(pane), kind, chats::BY);
                if let Ok(answer) = self.shared.ask(&address, ChatRequest::OpenChat(opening))
                    && let Some(failure) = answer.failure()
                {
                    self.shared.report(&address, failure.message.clone());
                }
            }
            (None, Some(agent)) => self.shared.start_agent(address, pane, &agent),
            (None, None) => {}
        }
        Ok(pane.as_u64())
    }

    /// A new terminal in the Workspace, a Tab of its own on the desktop, with `agent`
    /// started in it; returns its Pane.
    pub fn create_terminal(
        &self,
        address: String,
        workspace: u64,
        agent: Option<String>,
    ) -> Result<u64, MobileError> {
        let pane = self.shared.create(
            &address,
            LayoutCommand::CreateTab {
                workspace_id: WorkspaceId::from_u64(workspace),
                name: None,
                cwd_from: None,
            },
        )?;
        if let Some(agent) = agent {
            self.shared.start_agent(address, pane, &agent);
        }
        Ok(pane.as_u64())
    }

    pub fn worktree_options(
        &self,
        address: String,
        workspace: u64,
    ) -> Result<WorktreeOptions, MobileError> {
        let workspace_id = WorkspaceId::from_u64(workspace);
        let settings = ask!(
            self.shared,
            &address,
            RepositoryRequest::GetRepositorySettings(WorkspaceQuery { workspace_id })
        )?;
        let listed = self.shared.branches(&address, workspace_id, None)?;
        let current = self
            .shared
            .lock()
            .devices
            .get(&address)
            .and_then(|device| device.model.workspace_git().get(&workspace_id))
            .and_then(|git| git.root_repository())
            .and_then(|repository| repository.branch.clone());
        Ok(WorktreeOptions {
            branches: listed.local.into_iter().chain(listed.remote).collect(),
            current,
            setup: settings.runs_setup,
            setup_approved: settings.setup_approved,
        })
    }

    pub fn rename_workspace(&self, address: String, workspace: u64, name: String) {
        let name = name.trim().to_owned();
        if !name.is_empty() {
            self.shared.apply_layout(
                &address,
                LayoutCommand::RenameWorkspace {
                    workspace_id: WorkspaceId::from_u64(workspace),
                    name,
                },
            );
        }
    }

    /// Pinned Workspaces come first on every Client (ADR 0103).
    pub fn pin_workspace(&self, address: String, workspace: u64, pinned: bool) {
        self.shared.apply_layout(
            &address,
            LayoutCommand::PinWorkspace {
                workspace_id: WorkspaceId::from_u64(workspace),
                pinned,
            },
        );
    }

    /// Moves the Workspace to `index` in the Device's list, within the pinned ones or the
    /// others, whichever it is of.
    pub fn move_workspace(&self, address: String, workspace: u64, index: u32) {
        self.shared.apply_layout(
            &address,
            LayoutCommand::MoveWorkspace {
                workspace_id: WorkspaceId::from_u64(workspace),
                target_index: index,
                pinned: None,
            },
        );
    }

    /// Ends the Workspace's terminals; its files stay.
    pub fn close_workspace(&self, address: String, workspace: u64) {
        self.shared.apply_layout(
            &address,
            LayoutCommand::CloseWorkspace {
                workspace_id: WorkspaceId::from_u64(workspace),
            },
        );
    }

    /// Closes one terminal, and its Workspace with its last one, as on the desktop.
    pub fn close_terminal(&self, address: String, pane: u64) {
        self.shared.apply_layout(
            &address,
            LayoutCommand::ClosePane {
                pane_id: PaneId::from_u64(pane),
            },
        );
    }

    /// What removing the Managed Worktree would take, for the person to see first.
    pub fn worktree_removal(
        &self,
        address: String,
        workspace: u64,
    ) -> Result<WorktreeRemoval, MobileError> {
        let preview = ask!(
            self.shared,
            &address,
            WorktreeRequest::PreviewWorktreeRemoval(WorkspaceQuery {
                workspace_id: WorkspaceId::from_u64(workspace),
            })
        )?;
        Ok(WorktreeRemoval {
            folder: preview.root_directory.to_string_lossy().into_owned(),
            branch: preview.branch,
            unmerged: preview.unmerged,
            changes: preview.changes,
            change_count: preview.change_count,
            teardown: preview.teardown,
            teardown_approved: preview.teardown_approved,
        })
    }

    /// Removes the worktree as `shown`: with its changes when there were some, after the
    /// teardown it named unless `skip_teardown`, offered once that failed
    /// ([`MobileError::TeardownFailed`]).
    pub fn remove_worktree(
        &self,
        address: String,
        workspace: u64,
        shown: WorktreeRemoval,
        delete_branch: bool,
        skip_teardown: bool,
    ) -> Result<(), MobileError> {
        ask!(
            self.shared,
            &address,
            LayoutRequest::ApplyLayout(LayoutCommand::RemoveWorktree {
                workspace_id: WorkspaceId::from_u64(workspace),
                force: shown.change_count > 0,
                delete_branch: shown.branch.is_some() && delete_branch,
                teardown: match shown.teardown {
                    _ if skip_teardown => WorktreeTeardown::Skip,
                    Some(teardown) => WorktreeTeardown::Run(Some(teardown)),
                    None => WorktreeTeardown::IfApproved,
                },
            })
        )
        .map(drop)
    }
}

impl Shared {
    /// Refuses where the Device has no Chats (ADR 0115).
    fn takes_chats(&self, address: &str) -> Result<(), MobileError> {
        match self.lock().devices.get(address) {
            Some(device) if device.status == DeviceStatus::Connected && !device.takes_chats => {
                Err(MobileError::ChatsUnsupported(chats::NO_CHATS.into()))
            }
            _ => Ok(()),
        }
    }

    /// Sends `request` and waits for its answer, which the connection's pump hands over.
    /// A Server without Chats is never asked for one (ADR 0115).
    pub(super) fn ask(
        &self,
        address: &str,
        request: impl Into<Request>,
    ) -> Result<Answer, MobileError> {
        let request = request.into();
        let answer = {
            let mut state = self.lock();
            let device = state
                .devices
                .get_mut(address)
                .filter(|device| device.status == DeviceStatus::Connected)
                .ok_or_else(|| MobileError::Connection("Not connected.".into()))?;
            let offered = match request {
                Request::Chat(_) => device.takes_chats,
                Request::Group(_) | Request::Team(_) => device.takes_groups,
                _ => true,
            };
            if !offered {
                return Err(MobileError::ChatsUnsupported(chats::NO_CHATS.into()));
            }
            let id = device
                .call(request)
                .ok_or_else(|| MobileError::Connection("Not connected.".into()))?;
            let (sender, answer) = mpsc::channel();
            device.waiting.insert(id, sender);
            answer
        };
        answer.recv().map_err(|_| {
            MobileError::Interrupted(
                "The connection ended before the answer came. It may have happened: look at the \
                 list once it is back."
                    .into(),
            )
        })
    }

    fn apply_layout(&self, address: &str, command: LayoutCommand) {
        if let Some(device) = self.lock().devices.get_mut(address) {
            device.call(LayoutRequest::ApplyLayout(command));
        }
    }

    fn create(&self, address: &str, command: LayoutCommand) -> Result<PaneId, MobileError> {
        let applied = ask!(self, address, LayoutRequest::ApplyLayout(command))?;
        match applied.result {
            LayoutResult::WorkspaceCreated { pane_id, .. }
            | LayoutResult::TabCreated { pane_id, .. } => Ok(pane_id),
            _ => Err(MobileError::Refused(
                "the Server returned no new terminal".into(),
            )),
        }
    }

    /// The repository's branches, after a fetch of the remote `fetch` names.
    fn branches(
        &self,
        address: &str,
        workspace_id: WorkspaceId,
        fetch: Option<&str>,
    ) -> Result<condr_core::GitBranches, MobileError> {
        ask!(
            self,
            address,
            GitRequest::GetGitBranches(GitBranchesRequest {
                workspace_id,
                fetch: fetch.is_some(),
                start: fetch.map(str::to_owned),
            })
        )
    }

    /// A remote branch is only as fresh as its last fetch (ADR 0083): one that fails is
    /// said, and the worktree starts from what is there.
    fn fetch_start(
        &self,
        address: &str,
        workspace_id: WorkspaceId,
        start: Option<&str>,
    ) -> Result<(), MobileError> {
        let Some(start) = start else {
            return Ok(());
        };
        let listed = self.branches(address, workspace_id, None)?;
        if !listed.remote.iter().any(|branch| branch == start) {
            return Ok(());
        }
        if let Some(error) = self
            .branches(address, workspace_id, Some(start))?
            .fetch_error
        {
            self.report(address, format!("{start} is as last fetched: {error}"));
        }
        Ok(())
    }

    fn report(&self, address: &str, message: String) {
        self.lock().push_event(Event::Error {
            address: address.to_owned(),
            message,
        });
        self.wake.notify_one();
    }

    /// Starts the Agent once the shell, and before it a new worktree's setup, is ready
    /// (ADR 0084). The phone drives that wait: one that leaves before the setup ends
    /// starts nothing.
    fn start_agent(self: &Arc<Self>, address: String, pane_id: PaneId, agent: &str) {
        let Some(kind) = AgentKind::parse_label(agent) else {
            return;
        };
        let shared = Arc::clone(self);
        let spawned = thread::Builder::new()
            .name("condr-agent-start".into())
            .spawn(move || {
                let mut busy_since = None;
                let start = AgentStart {
                    name: format!("{}-{}", kind.id(), pane_id.as_u64()),
                    kind,
                    pane_id,
                    args: Vec::new(),
                    timeout_ms: AGENT_START_TIMEOUT_MS,
                    conversation: None,
                    here: false,
                };
                loop {
                    let answer = shared.ask(&address, AgentRequest::StartAgent(start.clone()));
                    // A connection that ended shows on its Device.
                    let Ok(answer) = answer else {
                        return;
                    };
                    let Some(failure) = answer.failure() else {
                        return;
                    };
                    match failure.kind.as_str() {
                        kind::SETUP_RUNNING | kind::AGENT_WAIT_PENDING => {}
                        // The shell is not at its prompt, so nothing was typed yet.
                        kind::PANE_BUSY
                            if busy_since.get_or_insert_with(Instant::now).elapsed()
                                < SHELL_PATIENCE => {}
                        // Its command was typed; the terminal shows what came of it, such
                        // as an Agent asking whether to trust the folder.
                        kind::AGENT_TIMEOUT
                        | kind::AGENT_NOT_READY
                        | kind::AGENT_NOT_RUNNING
                        | kind::AGENT_CHANGED => return,
                        _ => return shared.report(&address, failure.message.clone()),
                    }
                    thread::sleep(START_POLL);
                }
            });
        if let Err(error) = spawned {
            tracing::warn!("could not start an Agent: {error}");
        }
    }
}

/// Whether the Workspace's Root is a repository of its own, which worktrees are made from.
pub(super) fn takes_worktrees(git: Option<&WorkspaceGitSnapshot>) -> bool {
    git.and_then(WorkspaceGitSnapshot::root_repository)
        .is_some_and(|repository| !repository.linked_worktree)
}

/// A path's separators on the Server's platform, by how the path starts.
fn separators(path: &str) -> &'static [char] {
    if path.starts_with('/') {
        &['/']
    } else {
        &['\\', '/']
    }
}

fn parent_directory(path: &str) -> Option<&str> {
    let separators = separators(path);
    let path = path.trim_end_matches(separators);
    let parent = &path[..path.rfind(separators)?];
    // A root keeps its separator: `/`, `C:\`.
    if parent.is_empty() || parent.ends_with(':') {
        return Some(&path[..parent.len() + 1]);
    }
    Some(parent)
}

pub(super) fn directory_name(path: &str) -> &str {
    path.rsplit(separators(path))
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::{directory_name, parent_directory};

    #[test]
    fn a_place_is_the_folder_above_in_the_servers_own_spelling() {
        for (path, parent, name) in [
            ("/home/me/code/condr", "/home/me/code", "code"),
            ("/srv", "/", "/"),
            (r"D:\work\api", r"D:\work", "work"),
            (r"D:\api", r"D:\", "D:"),
        ] {
            assert_eq!(parent_directory(path), Some(parent), "{path}");
            assert_eq!(directory_name(parent), name, "{path}");
        }
        assert_eq!(parent_directory("/"), None);
    }
}
