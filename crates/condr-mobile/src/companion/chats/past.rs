//! Finding a past conversation and going on with it (ADR 0115).

use super::*;
use condr_core::protocol::PastConversation as Listed;

/// How many are asked for at once.
const PAGE: u32 = 50;

/// What the CLIs have recorded, newest first.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PastConversations {
    pub conversations: Vec<PastConversation>,
    /// Where the next page begins, if there is one.
    pub next: Option<String>,
    /// The Agents whose list failed; the others' are here.
    pub failures: Vec<PastConversationFailure>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PastConversation {
    pub agent: AgentChoice,
    pub session: String,
    pub title: String,
    /// The folder it started in, and that folder's name.
    pub folder: String,
    pub folder_name: String,
    /// [`Companion::open_conversation`] then needs `here`.
    pub folder_missing: bool,
    pub branch: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub updated_at: u64,
    /// The Pane that has it open, to go to.
    pub pane: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct PastConversationFailure {
    pub agent: AgentChoice,
    pub message: String,
}

impl From<Listed> for PastConversation {
    fn from(listed: Listed) -> Self {
        let folder = listed.folder.to_string_lossy().into_owned();
        Self {
            agent: listed.agent.into(),
            session: listed.session_id,
            title: listed.title,
            folder_name: super::workspaces::directory_name(&folder).to_owned(),
            folder,
            folder_missing: listed.folder_missing,
            branch: listed.branch,
            updated_at: listed.updated_at,
            pane: listed.pane.map(|pane| pane.as_u64()),
        }
    }
}

#[uniffi::export]
impl Companion {
    /// The conversations of `workspace`'s folder and below, or the whole Device's, that fit
    /// `search`; `after` is an earlier page's `next`.
    pub fn past_conversations(
        &self,
        address: String,
        workspace: Option<u64>,
        search: String,
        after: Option<String>,
    ) -> Result<PastConversations, MobileError> {
        let search = search.trim();
        let listed = ask!(
            self.shared,
            &address,
            Ask::ListConversations(ConversationQuery {
                workspace: workspace.map(WorkspaceId::from_u64),
                agent: None,
                search: (!search.is_empty()).then(|| search.to_owned()),
                after,
                limit: PAGE,
            })
        )?;
        Ok(PastConversations {
            conversations: listed.conversations.into_iter().map(Into::into).collect(),
            next: listed.next,
            failures: listed
                .failures
                .into_iter()
                .map(|(agent, message)| PastConversationFailure {
                    agent: agent.into(),
                    message,
                })
                .collect(),
        })
    }

    /// Goes on with a past conversation, as a Chat or `in_terminal`, and returns its Pane,
    /// which is the one that has it where it is open already. `workspace` is the one on
    /// screen. `here` goes on in its folder, once the person has agreed that the Agent then
    /// changes other files ([`MobileError::FolderMissing`]).
    pub fn open_conversation(
        &self,
        address: String,
        conversation: PastConversation,
        workspace: Option<u64>,
        in_terminal: bool,
        here: bool,
    ) -> Result<u64, MobileError> {
        let opened = ask!(
            self.shared,
            &address,
            Ask::OpenConversation(ConversationOpen {
                agent: agent_kind(&conversation.agent.kind)?,
                session_id: conversation.session,
                folder: conversation.folder.into(),
                workspace: workspace.map(WorkspaceId::from_u64),
                in_terminal,
                here,
                by: BY,
            })
        )?;
        Ok(opened.pane.as_u64())
    }
}
