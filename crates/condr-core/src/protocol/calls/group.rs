//! `GroupService`'s requests and responses (ADR 0120).

use super::Caller;
use crate::chat::{MessageId, MessagePart};
use crate::group::{GroupEntry, GroupState};
use crate::{PaneId, TabId, WorkspaceId};

/// Who acts, and on which group chat: the one `group` names, else the one the caller is a
/// Member of, else the one it opened, else its Workspace's only one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GroupTarget {
    pub group: Option<PaneId>,
    pub by: Caller,
}

impl GroupTarget {
    pub const fn of(group: PaneId, by: Caller) -> Self {
        Self {
            group: Some(group),
            by,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupStart {
    pub team: String,
    /// `None`: the caller's.
    pub workspace: Option<WorkspaceId>,
    /// The first message, which goes to the new group whatever its target says.
    pub message: Option<GroupSend>,
    pub by: Caller,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GroupStarted {
    pub workspace: WorkspaceId,
    pub tab: TabId,
    pub group: PaneId,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupSend {
    pub target: GroupTarget,
    pub id: MessageId,
    pub parts: Vec<MessagePart>,
    /// Names beside those the text has with `@`.
    pub to: Vec<String>,
    /// The entry it replies to.
    pub reply_to: Option<u64>,
    /// Into the Turn under way, for a Member whose Agent takes it; else it waits.
    pub steer: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GroupSent {
    pub group: PaneId,
    /// Who it goes to, by name.
    pub to: Vec<String>,
    /// Every one of them is at work, so it waits and can be taken back.
    pub queued: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GroupMessageRef {
    pub target: GroupTarget,
    pub id: MessageId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GroupMemberAdd {
    pub target: GroupTarget,
    pub role: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GroupMemberRemove {
    pub target: GroupTarget,
    pub member: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GroupPageRequest {
    pub target: GroupTarget,
    /// The entry the page ends before; `None`: up to the last.
    pub before: Option<u64>,
    pub limit: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroupPage {
    pub entries: Vec<GroupEntry>,
    /// There are entries before the first.
    pub earlier: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupStatus {
    pub group: PaneId,
    pub workspace: WorkspaceId,
    pub state: GroupState,
}
