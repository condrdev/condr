//! `condr worktree …`: Managed Worktrees of a repository Workspace (ADR 0002, ADR 0083),
//! so an orchestrator can give each Agent a checkout of its own.

use super::workspace::{caller_workspace, tab_info, workspace_info};
use super::*;
use condr_core::WorktreeSetup;
use condr_core::protocol::WorktreeTeardown;
use condr_core::protocol::kind::{CHAT_UNSUPPORTED, FOLDER_NOT_TRUSTED};
use std::io::Read as _;

#[derive(Subcommand)]
pub(crate) enum WorktreeCommand {
    /// Check BRANCH out in a new Managed Worktree and open a Workspace on it; a branch that
    /// does not exist yet is made, and one only a remote has tracks it
    Create {
        branch: String,
        /// The repository's Workspace; defaults to the calling Pane's
        #[arg(long, value_name = "ID")]
        parent: Option<u64>,
        /// Where a new branch starts: a local branch, or a remote one such as `origin/main`,
        /// fetched first; defaults to the repository's HEAD
        #[arg(long, value_name = "REF")]
        from: Option<String>,
        /// Start this Agent in the new Workspace's first Pane, named after the branch
        #[arg(long, value_name = "KIND")]
        agent: Option<String>,
        /// The Agent in a Chat, with --prompt as its first message
        #[arg(long, requires = "agent")]
        chat: bool,
        /// Consent to the hooks and MCP servers the worktree brings, which the Agent then
        /// remembers
        #[arg(long, requires = "chat")]
        trust_folder: bool,
        /// The Agent's first prompt; `-` reads it from stdin
        #[arg(long, value_name = "TEXT", requires = "agent")]
        prompt: Option<String>,
        /// Approve and run the setup the repository's condr.toml declares; without it an
        /// unapproved setup is skipped
        #[arg(long)]
        trust: bool,
        /// Ask every connected GUI to show the new Workspace
        #[arg(long)]
        focus: bool,
    },
    /// The repository's linked worktrees, each with the Workspace open on it, and its
    /// local and remote branches as the last fetch left them
    List {
        /// The repository's Workspace; defaults to the calling Pane's
        #[arg(long, value_name = "ID")]
        parent: Option<u64>,
    },
    /// Open an existing linked worktree of the repository in a Workspace; Condr will not
    /// remove a worktree it did not create
    Open {
        path: PathBuf,
        /// The repository's Workspace; defaults to the calling Pane's
        #[arg(long, value_name = "ID")]
        parent: Option<u64>,
        /// Ask every connected GUI to show the new Workspace
        #[arg(long)]
        focus: bool,
    },
    /// Remove a Managed Worktree and close its Workspace, after the teardown its
    /// condr.toml declares; refuses uncommitted or untracked files unless forced, and the
    /// branch stays unless deleted
    Remove {
        workspace_id: u64,
        /// Remove it with its uncommitted and untracked files, which are lost
        #[arg(long)]
        force: bool,
        /// Delete its branch too
        #[arg(long)]
        delete_branch: bool,
        /// Approve and run the teardown condr.toml declares, which otherwise runs only
        /// once approved
        #[arg(long, conflicts_with = "skip_teardown")]
        trust: bool,
        /// Remove it without running the teardown
        #[arg(long)]
        skip_teardown: bool,
    },
}

pub(crate) fn run_worktree(device: Option<&str>, command: WorktreeCommand) -> i32 {
    run(device, |client| worktree(client, device, command))
}

fn worktree(
    client: &mut ClientConnection,
    device: Option<&str>,
    command: WorktreeCommand,
) -> Result<Value, CliError> {
    match command {
        WorktreeCommand::Create {
            branch,
            parent,
            from,
            agent,
            chat,
            prompt,
            trust,
            trust_folder,
            focus,
        } => {
            // Before the worktree is made: what the Agent could not start with leaves none.
            if chat {
                super::chat::takes_chats(client)?;
            }
            let parent = parent_workspace(client, device, parent)?;
            let mut prompt = match prompt {
                Some(prompt) if prompt == "-" => {
                    let mut text = String::new();
                    io::stdin().read_to_string(&mut text)?;
                    Some(text)
                }
                prompt => prompt,
            };
            let agent = agent
                .map(|kind| {
                    let kind = super::agent::agent_kind(&kind)?;
                    if chat && kind.chat().is_none() {
                        return Err(CliError::new(
                            CHAT_UNSUPPORTED,
                            format!("{} has no Chat", kind.label()),
                        ));
                    }
                    // A Chat is sent its first message once it is open.
                    let args = match prompt.take_if(|_| !chat) {
                        None => Vec::new(),
                        Some(prompt) => {
                            kind.spec().initial_prompt.args(&prompt).ok_or_else(|| {
                                CliError::new(
                                    "agent_unsupported",
                                    format!("{} takes no first prompt", kind.label()),
                                )
                            })?
                        }
                    };
                    Ok::<_, CliError>((kind, args))
                })
                .transpose()?;
            let mut warnings = Vec::new();
            if let Some(start) = &from {
                // A remote start point is only as fresh as its last fetch.
                let fetched = client.git_branches(parent, true, Some(start.clone()))??;
                warnings.extend(fetched.fetch_error);
            }
            let LayoutResult::WorkspaceCreated {
                workspace_id,
                tab_id,
                ..
            } = apply(
                client,
                LayoutCommand::CreateWorktree {
                    parent_workspace_id: parent,
                    branch: branch.clone(),
                    start: from,
                    setup: if trust {
                        // --trust approves whatever the file says.
                        WorktreeSetup::Run(None)
                    } else {
                        WorktreeSetup::IfApproved
                    },
                    folder: None,
                    copy_include: true,
                    chat: None,
                },
            )?
            else {
                return Err(CliError::new(
                    "worktree_create_failed",
                    "the Server returned no created Workspace ID",
                ));
            };
            if focus {
                apply(client, LayoutCommand::ActivateWorkspace { workspace_id })?;
            }
            let session = client.session()?;
            let workspace = find_workspace(&session, workspace_id.as_u64())?;
            let tab = workspace
                .tab(tab_id)
                .ok_or_else(|| CliError::new("tab_not_found", "the created Tab vanished"))?;
            let pane = tab.focused_pane().map(|pane| pane.id());
            let mut output = json!({
                "workspace": workspace_info(workspace),
                "tab": tab_info(workspace, tab),
                "root_pane": pane.map(|pane| pane_info(client, workspace, tab, pane)),
                "setup": client.worktree_setup_status(workspace_id)?,
                "warnings": warnings,
            });
            if let (Some((kind, args)), Some(pane)) = (agent, pane) {
                let target = pane.as_u64().to_string();
                let started = super::agent::agent(
                    client,
                    device,
                    super::AgentCommand::Start {
                        name: agent_name(&branch),
                        kind: kind.id().to_owned(),
                        pane: pane.as_u64(),
                        chat,
                        trust_folder,
                        resume: None,
                        here: false,
                        timeout: 30_000,
                        args,
                    },
                );
                output["agent"] = match started {
                    // The Chat asks in its Pane, and takes the prompt meanwhile.
                    Err(error) if error.code == FOLDER_NOT_TRUSTED => {
                        warnings.push(error.message);
                        output["warnings"] = json!(warnings);
                        super::chat::find_agent(client, &target)?.map(super::agent::agent_info)
                    }
                    started => started?.get("agent").cloned(),
                }
                .into();
                if let Some(text) = prompt {
                    let sent = super::agent::agent(
                        client,
                        device,
                        super::AgentCommand::Prompt {
                            target,
                            text,
                            steer: false,
                            replace: None,
                            end_processes: false,
                            wait: false,
                            until: Vec::new(),
                            timeout: None,
                        },
                    )?;
                    output["agent"] = sent["agent"].clone();
                    output["message_id"] = sent["message_id"].clone();
                }
            }
            Ok(output)
        }
        WorktreeCommand::List { parent } => {
            let parent = parent_workspace(client, device, parent)?;
            let branches = client.git_branches(parent, false, None)??;
            let session = client.session()?;
            let worktrees: Vec<Value> = branches
                .worktrees
                .iter()
                .map(|worktree| {
                    json!({
                        "root_directory": worktree.root,
                        "branch": worktree.branch,
                        "workspace_id": session
                            .workspace_by_root(&worktree.root)
                            .map(|workspace| workspace.id().as_u64()),
                    })
                })
                .collect();
            Ok(json!({
                "worktrees": worktrees,
                "local_branches": branches.local,
                "remote_branches": branches.remote,
            }))
        }
        WorktreeCommand::Open {
            path,
            parent,
            focus,
        } => {
            let parent = parent_workspace(client, device, parent)?;
            let root_directory = match device {
                Some(_) => path,
                None => std::path::absolute(path)?,
            };
            let LayoutResult::WorkspaceCreated { workspace_id, .. } = apply(
                client,
                LayoutCommand::OpenWorktree {
                    parent_workspace_id: parent,
                    root_directory,
                },
            )?
            else {
                return Err(CliError::new(
                    "worktree_open_failed",
                    "the Server returned no created Workspace ID",
                ));
            };
            if focus {
                apply(client, LayoutCommand::ActivateWorkspace { workspace_id })?;
            }
            let session = client.session()?;
            let workspace = find_workspace(&session, workspace_id.as_u64())?;
            Ok(json!({ "workspace": workspace_info(workspace) }))
        }
        WorktreeCommand::Remove {
            workspace_id,
            force,
            delete_branch,
            trust,
            skip_teardown,
        } => {
            find_workspace(&client.session()?, workspace_id)?;
            apply(
                client,
                LayoutCommand::RemoveWorktree {
                    workspace_id: WorkspaceId::from_u64(workspace_id),
                    force,
                    delete_branch,
                    teardown: if skip_teardown {
                        WorktreeTeardown::Skip
                    } else if trust {
                        WorktreeTeardown::Run(None)
                    } else {
                        WorktreeTeardown::IfApproved
                    },
                },
            )?;
            let mut output = json!({ "removed": workspace_id });
            let notices = client.take_notices();
            if !notices.is_empty() {
                output["notices"] = json!(notices);
            }
            Ok(output)
        }
    }
}

/// An Agent name, `[a-z][a-z0-9_-]{0,31}`, for the branch it works on: `feat/Login` is
/// `feat-login`.
fn agent_name(branch: &str) -> String {
    let mut name = String::new();
    for character in branch.chars().flat_map(char::to_lowercase) {
        if character.is_ascii_lowercase() || (!name.is_empty() && character.is_ascii_digit()) {
            name.push(character);
        } else if !name.is_empty() && !name.ends_with('-') && character != '_' {
            name.push('-');
        } else if !name.is_empty() && character == '_' {
            name.push('_');
        }
    }
    let name: String = name.trim_end_matches(['-', '_']).chars().take(32).collect();
    let name = name.trim_end_matches(['-', '_']);
    if name.is_empty() {
        "agent".to_owned()
    } else {
        name.to_owned()
    }
}

/// `--parent`, else the calling Pane's Workspace; a worktree's own Workspace stands for the
/// repository it came from.
fn parent_workspace(
    client: &mut ClientConnection,
    device: Option<&str>,
    parent: Option<u64>,
) -> Result<WorkspaceId, CliError> {
    let session = client.session()?;
    let workspace = match parent {
        Some(id) => find_workspace(&session, id)?,
        None => caller_workspace(&session, device)
            .and_then(|id| session.workspace(id))
            .ok_or_else(|| {
                CliError::new(
                    "workspace_not_found",
                    "not running in a Condr Pane of this Device; pass --parent",
                )
            })?,
    };
    Ok(workspace
        .worktree()
        .map_or(workspace.id(), |worktree| worktree.parent_workspace_id()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn agent_names_follow_the_branch_within_the_name_rule() {
        for (branch, name) in [
            ("feat/Login-2", "feat-login-2"),
            ("fix_ime", "fix_ime"),
            ("2026/中文", "agent"),
            ("--x//y", "x-y"),
            (
                "worktree/a-very-long-branch-name-that-goes-on",
                "worktree-a-very-long-branch-name",
            ),
        ] {
            assert_eq!(super::agent_name(branch), name, "{branch}");
        }
    }
}
