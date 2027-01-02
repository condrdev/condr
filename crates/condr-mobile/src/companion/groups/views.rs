//! What Swift and Kotlin read of a group chat (ADR 0120), as of a Chat.

use crate::companion::chats::views::{parts, sender};
use crate::{
    AgentStatus, ChatAnswerOutcome, ChatBlock, ChatEnded, ChatPart, ChatSender, ChatStepKind,
};
use condr_core::chat::{RequestOutcome, Sender};
use condr_core::group::{self, MAX_WAKES};
use condr_core::{AgentDisplayState, can_join_team};

/// What the app draws again, given by [`super::Group::take`]; what is absent or empty is as
/// it was.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct GroupChanges {
    /// The conversation's rows, first to last; one that is not among them is gone.
    pub order: Option<Vec<u64>>,
    pub rows: Vec<GroupRow>,
    pub now: Option<GroupNow>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GroupRow {
    pub id: u64,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    pub content: GroupRowContent,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum GroupRowContent {
    /// What the person wrote.
    Mine {
        /// None from an app, which carries no label.
        sender: Option<ChatSender>,
        /// To show: a Member it names is a [`ChatPart::Mention`].
        parts: Vec<ChatPart>,
        reply: Option<GroupAuthor>,
        /// Those it does not reach any more, by name.
        undelivered: Vec<String>,
    },
    /// What a Member or an Agent from outside said.
    Said {
        by: GroupSpeaker,
        /// A Member it names is a link to `condr-member:` and its name.
        blocks: Vec<ChatBlock>,
        /// Anyone but the person, whom a Member answers anyway.
        reply: Option<GroupAuthor>,
        undelivered: Vec<String>,
        /// What the Member's Turn changed, which its Chat shows.
        changed: Option<GroupChanged>,
    },
    Joined {
        member: String,
    },
    Left {
        member: String,
    },
    /// Someone answered what a Member asked.
    Answered {
        member: String,
        request: String,
        outcome: ChatAnswerOutcome,
        by: GroupAuthor,
    },
    /// The Member had nothing to say to the person.
    Silent {
        member: String,
    },
    Failed {
        by: GroupSpeaker,
        detail: String,
        /// Whether [`super::Group::retry`] has the Member go on.
        retries: bool,
    },
    /// The Member was stopped, or all of them.
    Stopped {
        member: Option<String>,
        by: Option<GroupAuthor>,
    },
    /// Of a kind this build does not know.
    Unknown,
}

/// Whom a line names.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum GroupAuthor {
    /// The person, from an app.
    You,
    Other {
        sender: ChatSender,
    },
}

impl From<&Sender> for GroupAuthor {
    fn from(from: &Sender) -> Self {
        sender(Some(from)).map_or(Self::You, |sender| Self::Other { sender })
    }
}

/// Who stands over what was said.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GroupSpeaker {
    /// None for an Agent from outside that has no name.
    pub name: Option<String>,
    /// A Member's Agent, by its id as [`crate::AgentView::kind`], and its Chat's Pane; none for
    /// one from outside, or that was removed.
    pub kind: Option<String>,
    pub member: Option<u64>,
    /// Where an Agent from outside is.
    pub pane: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Record)]
pub struct GroupChanged {
    pub files: u32,
    pub added: u32,
    pub deleted: u32,
}

/// How the group is, apart from what was said.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct GroupNow {
    /// As [`crate::ChatNow::updating`].
    pub updating: bool,
    pub ended: Option<ChatEnded>,
    /// Whether [`super::Group::load_earlier`] brings more.
    pub earlier: bool,
    pub members: Vec<GroupMember>,
    /// The Roles another Member can have; empty once there is no place for one.
    pub roles: Vec<GroupRole>,
    /// The messages no Member was given yet, oldest first.
    pub queue: Vec<GroupQueued>,
    pub paused: Option<GroupPause>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GroupMember {
    pub name: String,
    pub leader: bool,
    /// Its Chat's.
    pub pane: u64,
    /// Its Agent's id, as [`crate::AgentView::kind`], and name.
    pub kind: String,
    pub agent: String,
    pub status: AgentStatus,
    /// What it waits for, or why it failed.
    pub detail: Option<String>,
    /// What it does just now; none while it thinks.
    pub activity: Option<GroupActivity>,
    /// Since when it is at work.
    pub since: Option<u64>,
    /// How many messages wait for it.
    pub waiting: u32,
    /// The person waits for its answer.
    pub awaited: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GroupActivity {
    /// None while it writes.
    pub kind: Option<ChatStepKind>,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GroupRole {
    pub name: String,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GroupQueued {
    /// What [`super::Group::take_back`] takes.
    pub id: String,
    pub parts: Vec<ChatPart>,
    pub sender: Option<ChatSender>,
    /// Whom it waits for, by name.
    pub to: Vec<String>,
}

/// Why nobody is given anything until someone goes on.
#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum GroupPause {
    /// The Members woke each other so often.
    Wakes { count: u32 },
    /// The Server restarted.
    Restarted,
    /// Someone stopped everyone.
    Stopped,
}

/// Whom a message goes to.
#[derive(Clone, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum GroupGoes {
    Everyone,
    To { names: Vec<String> },
}

/// A message that another one answers.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GroupReplied {
    /// What [`super::Group::send`] takes.
    pub row: u64,
    pub by: GroupAuthor,
    /// What it says; empty for one that is not here any more.
    pub parts: Vec<ChatPart>,
}

/// A message that was taken back, which goes to the same Members when it is sent again.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct GroupTaken {
    pub parts: Vec<ChatPart>,
    pub reply: Option<GroupReplied>,
}

/// What came of a message.
#[derive(Clone, Debug, Eq, PartialEq, uniffi::Record)]
pub struct GroupSent {
    pub to: Vec<String>,
    /// All of them are at work, so it waits and can be taken back.
    pub queued: bool,
}

/// A Team a group chat can be started with.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TeamChoice {
    pub name: String,
    /// Each Role's Agent, by its id, the Leader's first.
    pub kinds: Vec<String>,
    /// The Agent of a Role that has no Chat, by name: the Team cannot start with it.
    #[uniffi(default = None)]
    pub unfit: Option<String>,
}

impl From<&condr_core::Team> for TeamChoice {
    fn from(team: &condr_core::Team) -> Self {
        let mut roles: Vec<_> = team.roles.iter().collect();
        roles.sort_by_key(|role| !role.leader);
        let kinds = roles.iter().map(|role| role.agent.spec().id.to_owned());
        Self {
            name: team.name.clone(),
            kinds: kinds.collect(),
            unfit: (roles.iter().map(|role| role.agent))
                .find(|agent| !can_join_team(*agent))
                .map(|agent| agent.label().to_owned()),
        }
    }
}

impl From<&group::GroupMemberState> for GroupMember {
    fn from(member: &group::GroupMemberState) -> Self {
        let activity = member.activity.as_ref().map(|activity| GroupActivity {
            kind: activity.category.map(Into::into),
            title: activity.title.clone(),
        });
        Self {
            name: member.name.clone(),
            leader: member.leader,
            pane: member.pane.as_u64(),
            kind: member.agent.spec().id.to_owned(),
            agent: member.agent.label().to_owned(),
            status: AgentDisplayState::of(member.state, false).into(),
            detail: member.detail.clone().filter(|detail| !detail.is_empty()),
            activity,
            since: member.since,
            waiting: member.waiting,
            awaited: member.awaited,
        }
    }
}

impl From<&group::GroupState> for GroupNow {
    fn from(state: &group::GroupState) -> Self {
        let full = state.members.len() >= state.max_members as usize;
        let roles = state.roles.iter().filter(|_| !full);
        Self {
            members: state.members.iter().map(Into::into).collect(),
            roles: roles
                .map(|role| GroupRole {
                    name: role.name.clone(),
                    kind: role.agent.spec().id.to_owned(),
                })
                .collect(),
            queue: state.queue.iter().map(Into::into).collect(),
            paused: state.paused.map(|pause| match pause {
                group::GroupPause::Wakes => GroupPause::Wakes { count: MAX_WAKES },
                group::GroupPause::Restarted => GroupPause::Restarted,
                group::GroupPause::Stopped => GroupPause::Stopped,
            }),
            ..Self::default()
        }
    }
}

impl From<&group::GroupQueued> for GroupQueued {
    fn from(queued: &group::GroupQueued) -> Self {
        let message = &queued.message;
        Self {
            id: message.id.to_string(),
            parts: parts(&message.parts),
            sender: sender(Some(&message.from)),
            to: message.to.clone(),
        }
    }
}

impl From<RequestOutcome> for ChatAnswerOutcome {
    fn from(outcome: RequestOutcome) -> Self {
        match outcome {
            RequestOutcome::Allowed => Self::Allowed,
            RequestOutcome::AlwaysAllowed => Self::AlwaysAllowed,
            RequestOutcome::Denied => Self::Denied,
            RequestOutcome::Answered => Self::Answered,
        }
    }
}
