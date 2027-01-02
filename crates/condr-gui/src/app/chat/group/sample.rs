//! Group chats made up for the tests and the screenshots.

use super::GroupView;
use crate::app::{Condr, ConnectionKey};
use condr_client::chat::Received;
use condr_core::chat::{MessageId, MessagePart, Origin, Sender, SenderKind, ToolCategory};
use condr_core::group::{
    GroupActivity, GroupEntry, GroupEntryContent, GroupMemberState, GroupMessage, GroupPause,
    GroupQueued, GroupRole, GroupState, GroupUpdate,
};
use condr_core::{AgentKind, AgentState, ChatContent, GroupContent, PaneContent, PaneId};
use gpui_kit::*;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// What a group chat holds, built up in its order.
#[derive(Clone)]
pub(in crate::app) struct GroupSample {
    pub(in crate::app) state: GroupState,
    pub(in crate::app) entries: Vec<GroupEntry>,
    pub(in crate::app) earlier: bool,
    /// Its Members' Panes, which the Session has.
    content: GroupContent,
    /// The minute the next Entry is of.
    minute: u64,
}

impl GroupSample {
    /// `team` with a Member by each name, its Role's or `<role>-<n>`; the first leads.
    pub(in crate::app) fn new(team: &str, root: PathBuf, members: &[(&str, AgentKind)]) -> Self {
        let role = |name: &str| match name.rsplit_once('-') {
            Some((role, number)) if number.parse::<u32>().is_ok() => role.to_owned(),
            _ => name.to_owned(),
        };
        let panes = members.iter().enumerate().map(|(at, (name, agent))| {
            let chat = ChatContent::new(*agent, root.clone());
            ((*name).to_owned(), role(name), at == 0, chat)
        });
        let content = GroupContent::new(team.into(), panes.collect()).expect("a group");
        let states = content.members.iter().map(|member| GroupMemberState {
            name: member.name.clone(),
            role: member.role.clone(),
            leader: member.leader,
            pane: member.pane(),
            agent: member.chat().agent,
            state: AgentState::Idle,
            detail: None,
            activity: None,
            since: None,
            waiting: 0,
            awaited: false,
        });
        let first = members.iter().filter(|(name, _)| role(name) == *name);
        let roles = first.map(|(name, agent)| GroupRole {
            name: (*name).to_owned(),
            agent: *agent,
            description: String::new(),
        });
        Self {
            state: GroupState {
                team: team.into(),
                members: states.collect(),
                roles: roles.collect(),
                max_members: 8,
                queue: Vec::new(),
                paused: None,
                requester: None,
            },
            entries: Vec::new(),
            earlier: false,
            content,
            minute: 0,
        }
    }

    pub(in crate::app) fn member(&mut self, name: &str) -> &mut GroupMemberState {
        let mut members = self.state.members.iter_mut();
        members.find(|member| member.name == name).expect(name)
    }

    /// The Member `name` has been at `title` for so long.
    pub(in crate::app) fn works(
        &mut self,
        name: &str,
        category: ToolCategory,
        title: &str,
        seconds: u64,
    ) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let member = self.member(name);
        member.state = AgentState::Working;
        member.since = Some(now.as_millis() as u64 - seconds * 1000);
        member.activity = Some(GroupActivity {
            category: Some(category),
            title: title.into(),
        });
    }

    pub(in crate::app) fn push(&mut self, content: GroupEntryContent) -> &mut GroupEntry {
        let id = self.entries.len() as u64 + 1;
        self.minute += 2;
        self.entries.push(GroupEntry {
            id,
            at: 1_790_000_000_000 + self.minute * 60_000,
            content,
        });
        self.entries.last_mut().expect("an Entry was pushed")
    }

    /// `from` says `text` to `to`; "you" is the person.
    pub(in crate::app) fn says(
        &mut self,
        from: &str,
        text: &str,
        to: &[&str],
    ) -> &mut GroupMessage {
        let id = self.entries.len() as u128 + 1;
        let message = said(id, from, text, to);
        match &mut self.push(GroupEntryContent::Message(message)).content {
            GroupEntryContent::Message(message) => message,
            _ => unreachable!("a message was pushed"),
        }
    }

    /// As `says`, an answer to the last thing `asker` said.
    #[cfg(target_os = "macos")]
    pub(in crate::app) fn answers(
        &mut self,
        from: &str,
        text: &str,
        asker: &str,
    ) -> &mut GroupMessage {
        let author = sender(asker);
        let asked = self.entries.iter().rev().find(|entry| {
            matches!(&entry.content, GroupEntryContent::Message(message) if message.from == author)
        });
        let entry = asked.expect("it asked").id;
        let message = self.says(from, text, &[]);
        message.reply = Some(condr_core::group::GroupReply { entry, author });
        message
    }

    /// The person's message `text` waits for `to`.
    pub(in crate::app) fn queues(&mut self, text: &str, to: &str) {
        let id = 1_000 + self.state.queue.len() as u128;
        self.state.queue.push(GroupQueued {
            at: 1_790_000_000_000,
            message: said(id, "you", text, &[to]),
        });
    }

    pub(in crate::app) fn pause(&mut self, pause: GroupPause) {
        self.state.paused = Some(pause);
    }

    /// All of it, as a watch's first update.
    pub(in crate::app) fn update(&self) -> GroupUpdate {
        GroupUpdate {
            replace: true,
            earlier: self.earlier,
            entries: self.entries.clone(),
            state: Some(self.state.clone()),
        }
    }
}

fn said(id: u128, from: &str, text: &str, to: &[&str]) -> GroupMessage {
    GroupMessage {
        id: MessageId::from_u128(id),
        from: sender(from),
        pane: None,
        parts: vec![MessagePart::Text(text.into())],
        to: to.iter().map(|name| (*name).to_owned()).collect(),
        reply: None,
        undelivered: Vec::new(),
        changed: None,
    }
}

/// The person, a Member, or for a name with a capital an Agent from outside.
pub(in crate::app) fn sender(name: &str) -> Sender {
    let kind = match name {
        "you" => return Sender::user(Origin::Desktop),
        _ if name.starts_with(char::is_uppercase) => SenderKind::Agent,
        _ => SenderKind::TeamMember,
    };
    Sender {
        kind,
        name: Some(name.into()),
        origin: Origin::Cli,
    }
}

impl Condr {
    /// Makes Pane `pane` the group chat `sample` in this Client's Session, and unwatched: the
    /// Server keeps its terminal there, and knows nothing of the group.
    pub(in crate::app) fn put_group(
        &mut self,
        key: ConnectionKey,
        pane: PaneId,
        sample: &GroupSample,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<GroupView> {
        self.chats.groups.remove(&(key, pane));
        let content = PaneContent::Group(sample.content.clone());
        self.put_content(key, pane, content, window, cx);
        let group = self.group_view(key, pane);
        let group = group.expect("the group chat is on screen").clone();
        let update = sample.update();
        group.update(cx, |group, cx| {
            let received = group.received(Ok(update), cx);
            assert!(matches!(received, Received::Applied(())));
        });
        group
    }
}

#[cfg(test)]
impl GroupView {
    pub(in crate::app) fn open_for_test(&self) -> Option<PaneId> {
        self.open
    }

    /// Whom what is written goes to; "all" for everyone.
    pub(in crate::app) fn goes_for_test(&self, cx: &App) -> Vec<String> {
        match self.goes(&self.composer.draft(cx)) {
            condr_client::group::Goes::Everyone => vec!["all".into()],
            condr_client::group::Goes::To(names) => names,
        }
    }

    pub(in crate::app) fn texts_built_for_test(&self) -> usize {
        self.texts.built
    }
}
