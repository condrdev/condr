//! The group chats on screen (ADR 0120), each followed as a Chat is ([`rooms`]), and the
//! Teams one is started with.

use super::chats::{BY, Chat};
use super::rooms::Room;
use super::*;
use crate::{ChatFile, ChatPart};
use condr_client::group::Goes;
use condr_core::WorkspaceId;
use condr_core::chat::{MessageId, MessagePart, plain_text};
use condr_core::protocol::{
    ChatActor, ChatRequest, GroupMemberAdd, GroupMemberRemove, GroupMessageRef, GroupPage,
    GroupPageRequest, GroupRequest, GroupSend, GroupStart, GroupTarget, TeamRequest,
};

mod content;
mod views;

pub(super) use content::Content;
pub use views::*;

/// A group chat on screen, from [`Companion::open_group`] until [`Self::leave`], as a
/// [`Chat`] is: on its [`Change::Group`] the app takes what changed.
#[derive(uniffi::Object)]
pub struct Group {
    shared: Arc<Shared>,
    address: String,
    room: Arc<Room<Content>>,
}

#[uniffi::export]
impl Companion {
    /// The group chat in `pane`, now on screen.
    pub fn open_group(&self, address: String, pane: u64) -> Result<Arc<Group>, MobileError> {
        let room = self.shared.enter(&address, pane, true)?;
        Ok(Arc::new(Group {
            shared: Arc::clone(&self.shared),
            address,
            room,
        }))
    }

    /// The Device's Teams, by name.
    pub fn teams(&self, address: String) -> Result<Vec<TeamChoice>, MobileError> {
        let teams = ask!(self.shared, &address, TeamRequest::ListTeams(()))?;
        Ok(teams.iter().map(Into::into).collect())
    }

    /// Opens a group chat of the Team `team` in a Tab of its own, and returns its Pane.
    pub fn start_group(
        &self,
        address: String,
        workspace: u64,
        team: String,
    ) -> Result<u64, MobileError> {
        let start = GroupStart {
            team,
            workspace: Some(WorkspaceId::from_u64(workspace)),
            message: None,
            by: BY,
        };
        let started = ask!(self.shared, &address, GroupRequest::StartGroup(start))?;
        Ok(started.group.as_u64())
    }
}

#[uniffi::export]
impl Group {
    /// What changed since the last call, the first time everything.
    pub fn take(&self) -> GroupChanges {
        self.room.lock().take()
    }

    /// A message's text as it was written, for Copy and Select Text.
    pub fn text(&self, row: u64) -> Option<String> {
        let content = self.room.lock();
        Some(plain_text(&content.model.message(row)?.parts))
    }

    /// The message in `row`, as the next one is to answer it.
    pub fn reply(&self, row: u64) -> Option<GroupReplied> {
        let mut content = self.room.lock();
        let reply = content.reply(row)?;
        Some(content.replied(&reply))
    }

    /// Whom a message would go to, in reply to the row `reply_to` or to none.
    pub fn goes(&self, parts: Vec<ChatPart>, reply_to: Option<u64>) -> GroupGoes {
        let mut content = self.room.lock();
        let reply = reply_to.and_then(|entry| content.reply(entry));
        let parts: Vec<MessagePart> = parts.into_iter().map(Into::into).collect();
        match content.model.goes(&parts, reply.as_ref()) {
            Goes::Everyone => GroupGoes::Everyone,
            Goes::To(names) => GroupGoes::To { names },
        }
    }

    /// Sends a message to those it names, else to whom it replies, else to the Leader. Each
    /// gets it in the Turn under way where `steer` says so and its Agent takes it, else once it
    /// is at rest. If the connection ends before the answer it is sent once more, as a Chat's
    /// is.
    #[uniffi::method(default(steer = true))]
    pub fn send(
        &self,
        parts: Vec<ChatPart>,
        reply_to: Option<u64>,
        steer: bool,
    ) -> Result<GroupSent, MobileError> {
        let message = GroupSend {
            target: self.target(),
            id: MessageId::from_uuid(uuid::Uuid::now_v7()),
            parts: parts.into_iter().map(Into::into).collect(),
            to: Vec::new(),
            reply_to,
            steer,
        };
        let sent = self.shared.send_once_more(&self.room, || {
            let message = message.clone();
            ask!(
                self.shared,
                &self.address,
                GroupRequest::SendGroupMessage(message)
            )
        })?;
        Ok(GroupSent {
            to: sent.to,
            queued: sent.queued,
        })
    }

    /// Takes a message out of the queue and gives it back whole, to go where it went.
    pub fn take_back(&self, message: String) -> Result<GroupTaken, MobileError> {
        let message = GroupMessageRef {
            target: self.target(),
            id: message
                .parse()
                .map_err(|_| MobileError::Invalid(format!("no message {message}")))?,
        };
        let (reply, to) = self.room.lock().queued(message.id);
        let draft = ask!(
            self.shared,
            &self.address,
            GroupRequest::TakeBackGroupMessage(message)
        )?;
        let mut content = self.room.lock();
        let parts = content.model.named_again(draft.parts, reply.as_ref(), to);
        content.replying.clone_from(&reply);
        Ok(GroupTaken {
            parts: parts.iter().map(Into::into).collect(),
            reply: reply.map(|reply| content.replied(&reply)),
        })
    }

    /// Adds a Member of one of [`GroupNow::roles`].
    pub fn add_member(&self, role: String) -> Result<(), MobileError> {
        let target = self.target();
        let add = GroupMemberAdd { target, role };
        ask!(
            self.shared,
            &self.address,
            GroupRequest::AddGroupMember(add)
        )
        .map(drop)
    }

    /// Takes a Member, never the Leader, out of the group, and ends its Agent.
    pub fn remove_member(&self, member: String) -> Result<(), MobileError> {
        let target = self.target();
        let remove = GroupMemberRemove { target, member };
        ask!(
            self.shared,
            &self.address,
            GroupRequest::RemoveGroupMember(remove)
        )
    }

    /// Interrupts every Member.
    pub fn stop(&self) -> Result<(), MobileError> {
        let target = self.target();
        ask!(self.shared, &self.address, GroupRequest::StopGroup(target))
    }

    /// Lets a paused group go on.
    pub fn go_on(&self) -> Result<(), MobileError> {
        let target = self.target();
        ask!(
            self.shared,
            &self.address,
            GroupRequest::ContinueGroup(target)
        )
    }

    /// Has the Member go on whose failure `row` is.
    pub fn retry(&self, row: u64) -> Result<(), MobileError> {
        let Some(pane) = self.room.lock().model.retries(row) else {
            return Ok(());
        };
        let member = ChatActor { pane, by: BY };
        ask!(
            self.shared,
            &self.address,
            ChatRequest::ContinueChat(member)
        )
    }

    /// Brings the entries before the first row, which come as any change does.
    pub fn load_earlier(&self) -> Result<(), MobileError> {
        let Some(request) = self.room.lock().model.earlier_page(self.target()) else {
            return Ok(());
        };
        let page = ask!(
            self.shared,
            &self.address,
            GroupRequest::GetGroupEntries(request)
        )?;
        if self.room.lock().take_page(&request, page) {
            let change = Content::change(self.address.clone(), self.room.pane.as_u64());
            self.shared.lock().mark(change);
            self.shared.wake.notify_one();
        }
        Ok(())
    }

    /// The Chat of the Member in `pane`, for what it asks while the group is on screen; the
    /// person opens it with [`Companion::open_chat`].
    pub fn member(&self, pane: u64) -> Result<Arc<Chat>, MobileError> {
        let room = self.shared.enter(&self.address, pane, false)?;
        Ok(Arc::new(Chat {
            shared: Arc::clone(&self.shared),
            address: self.address.clone(),
            room,
        }))
    }

    /// As [`Chat::search_files`], and so the three after it.
    pub fn search_files(&self, query: String) -> Result<Vec<ChatFile>, MobileError> {
        let pane = self.room.pane;
        self.shared.search_files(&self.address, pane, query)
    }

    pub fn upload_image(
        &self,
        image: Vec<u8>,
        mime: String,
        name: Option<String>,
    ) -> Result<ChatPart, MobileError> {
        let pane = self.room.pane;
        self.shared
            .upload_image(&self.address, pane, image, mime, name)
    }

    pub fn upload_file(&self, path: String) -> Result<ChatPart, MobileError> {
        let pane = self.room.pane;
        self.shared.upload_file(&self.address, pane, &path)
    }

    pub fn image(&self, id: String) -> Result<Vec<u8>, MobileError> {
        self.shared.image(&self.address, self.room.pane, id)
    }

    /// The group chat is no longer on screen: its watch ends, and with it this object's use.
    pub fn leave(&self) {
        self.shared.leave(&self.address, &self.room);
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.leave();
    }
}

impl Group {
    fn target(&self) -> GroupTarget {
        GroupTarget::of(self.room.pane, BY)
    }
}
