//! A group chat as a Client reads it (ADR 0120): what the updates of its watch add up to, for
//! the GUI and the phones alike.

use crate::chat::{Received, Reopened};
use condr_core::chat::{MessagePart, SenderKind};
use condr_core::group::{
    GroupEntry, GroupEntryContent, GroupMemberState, GroupMessage, GroupReply, GroupState,
    GroupUpdate, Named, mentions, named_in,
};
use condr_core::protocol::{Failure, GroupPage, GroupPageRequest, GroupTarget, kind};
use condr_core::{AgentState, PaneId};

/// What a link to a Member, which opens its Chat, begins with; its name follows, and none
/// where all of them are meant.
pub const MEMBER_LINK: &str = "condr-member:";

/// How many entries one page has.
const PAGE: u32 = 100;

/// The part of a group chat a Client has: its last stretch, and as many earlier pages as were
/// asked for.
#[derive(Clone, Debug, Default)]
pub struct GroupModel {
    /// By `id`.
    entries: Vec<GroupEntry>,
    earlier: bool,
    /// `None` before the first update.
    state: Option<GroupState>,
    caught_up: bool,
    reopened: Reopened,
}

/// What an update changed, so that a Client draws only that again.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GroupChanges {
    /// Everything is new.
    pub replaced: bool,
    /// The entries added or changed.
    pub entries: Vec<u64>,
    pub state: bool,
}

/// Whom a message goes to, for the line that says so before it is sent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Goes {
    Everyone,
    /// By name; an Agent from outside that is replied to is among them.
    To(Vec<String>),
}

impl GroupModel {
    /// In the order they were said.
    pub fn entries(&self) -> &[GroupEntry] {
        &self.entries
    }

    pub fn entry(&self, id: u64) -> Option<&GroupEntry> {
        self.index(id).ok().map(|index| &self.entries[index])
    }

    pub fn message(&self, id: u64) -> Option<&GroupMessage> {
        match &self.entry(id)?.content {
            GroupEntryContent::Message(message) => Some(message),
            _ => None,
        }
    }

    /// Whether the Server has entries before the first one here.
    pub fn has_earlier(&self) -> bool {
        self.earlier
    }

    pub fn state(&self) -> Option<&GroupState> {
        self.state.as_ref()
    }

    pub fn members(&self) -> &[GroupMemberState] {
        self.state.as_ref().map_or(&[], |state| &state.members)
    }

    pub fn member(&self, name: &str) -> Option<&GroupMemberState> {
        self.members().iter().find(|member| member.name == name)
    }

    /// Whether the Client has all the Server has; not so before the first update, nor from
    /// a lost connection until the watch is open again.
    pub fn caught_up(&self) -> bool {
        self.caught_up
    }

    /// The connection is gone; what the Client has stays on screen.
    pub fn disconnected(&mut self) {
        self.caught_up = false;
    }

    fn index(&self, id: u64) -> Result<usize, usize> {
        self.entries.binary_search_by_key(&id, |entry| entry.id)
    }

    /// Takes in what the watch answered.
    pub fn receive(&mut self, outcome: Result<GroupUpdate, Failure>) -> Received<GroupChanges> {
        match outcome {
            Ok(update) => Received::Applied(self.apply(update)),
            Err(failure) if failure.is(kind::UNDECODABLE) => self.reopened.again(),
            Err(failure) => Received::Ended(failure.message),
        }
    }

    pub fn apply(&mut self, update: GroupUpdate) -> GroupChanges {
        let mut changes = GroupChanges {
            replaced: update.replace,
            ..GroupChanges::default()
        };
        if update.replace {
            self.entries.clear();
            self.earlier = update.earlier;
        }
        for entry in update.entries {
            // Older than what is here, and asked for by page as it is then.
            let first = self.entries.first();
            if !update.replace && self.earlier && first.is_some_and(|first| entry.id < first.id) {
                continue;
            }
            changes.entries.push(entry.id);
            self.put(entry);
        }
        if let Some(state) = update.state {
            self.state = Some(state);
            changes.state = true;
        }
        self.caught_up = true;
        changes
    }

    fn put(&mut self, entry: GroupEntry) {
        match self.index(entry.id) {
            Ok(index) => self.entries[index] = entry,
            Err(index) => self.entries.insert(index, entry),
        }
    }

    /// Asks for the page before the first entry here, where the Server has one.
    pub fn earlier_page(&self, target: GroupTarget) -> Option<GroupPageRequest> {
        self.earlier.then_some(GroupPageRequest {
            target,
            before: Some(self.entries.first()?.id),
            limit: PAGE,
        })
    }

    /// Adds the page `request` asked for, unless another came meanwhile; whether it was added.
    pub fn take_page(&mut self, request: &GroupPageRequest, page: GroupPage) -> bool {
        if self.earlier_page(request.target).as_ref() != Some(request) {
            return false;
        }
        page.entries.into_iter().for_each(|entry| self.put(entry));
        self.earlier = page.earlier;
        true
    }

    /// What a message says that replies to `entry`, if that is here.
    pub fn reply(&self, entry: u64) -> Option<GroupReply> {
        let author = self.message(entry)?.from.clone();
        Some(GroupReply { entry, author })
    }

    /// Whom the Server will give this message, which may reply to an entry, here or not.
    pub fn goes(&self, parts: &[MessagePart], reply: Option<&GroupReply>) -> Goes {
        let names: Vec<&str> = self.members().iter().map(|m| m.name.as_str()).collect();
        let mut to: Vec<String> = Vec::new();
        for mention in mentions(&named_in(parts), names.iter().copied()) {
            match mention.who {
                Named::Everyone => return Goes::Everyone,
                Named::Member(name) if !to.contains(&name) => to.push(name),
                Named::Member(_) => {}
            }
        }
        if !to.is_empty() {
            return Goes::To(to);
        }
        let author = reply.and_then(|reply| match reply.author.kind {
            SenderKind::User => None,
            SenderKind::TeamMember => {
                let member = self.member(reply.author.name.as_deref()?)?;
                Some(member.name.clone())
            }
            _ => {
                let message = self.message(reply.entry);
                let known = message.is_none_or(|message| message.pane.is_some());
                reply.author.name.clone().filter(|_| known)
            }
        });
        let leader = || self.members().iter().find(|member| member.leader);
        let to = author.or_else(|| Some(leader()?.name.clone()));
        Goes::To(to.into_iter().collect())
    }

    /// The `parts` of a message taken back that went `to` those: one that named them beside its
    /// text names them in it, to go there again.
    pub fn named_again(
        &self,
        mut parts: Vec<MessagePart>,
        reply: Option<&GroupReply>,
        to: Vec<String>,
    ) -> Vec<MessagePart> {
        let goes = self.goes(&parts, reply);
        if !to.is_empty() && goes != Goes::Everyone && goes != Goes::To(to.clone()) {
            let everyone = to.len() == self.members().len();
            let named = if everyone { vec!["all".into()] } else { to };
            let names: String = named.iter().map(|name| format!("@{name} ")).collect();
            parts.insert(0, MessagePart::Text(names));
        }
        parts
    }

    /// `text` with each Member it names as a link to [`MEMBER_LINK`] and its name.
    pub fn link_names(&self, text: &str) -> String {
        let mut linked = String::with_capacity(text.len());
        let mut at = 0;
        for mention in mentions(text, self.members().iter().map(|member| &*member.name)) {
            linked.push_str(&text[at..mention.range.start]);
            at = mention.range.end;
            let said = &text[mention.range];
            let name = match &mention.who {
                Named::Member(name) => name,
                Named::Everyone => "",
            };
            linked.push_str(&format!("[{said}]({MEMBER_LINK}{name})"));
        }
        linked.push_str(&text[at..]);
        linked
    }

    /// The Member to have go on from `entry`, which says that it failed: as long as that is
    /// the last that came of it.
    pub fn retries(&self, entry: u64) -> Option<PaneId> {
        let failed = |entry: &GroupEntry| match &entry.content {
            GroupEntryContent::Failed { member, .. } => Some(member.clone()),
            _ => None,
        };
        let member = failed(self.entry(entry)?)?;
        let mut later = self.entries.iter().rev();
        let last = later.find(|entry| failed(entry).as_ref() == Some(&member))?;
        let state = self.member(&member)?;
        (last.id == entry && state.state == AgentState::Error).then_some(state.pane)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use condr_core::AgentKind;
    use condr_core::chat::{MessageId, Origin, Sender};
    use condr_core::protocol::Caller;

    fn said(id: u64, kind: SenderKind, name: Option<&str>, pane: Option<u64>) -> GroupEntry {
        let message = GroupMessage {
            id: MessageId::from_u128(id.into()),
            from: Sender {
                kind,
                name: name.map(str::to_owned),
                origin: Origin::Desktop,
            },
            pane: pane.map(PaneId::from_u64),
            parts: vec![MessagePart::Text("hi".into())],
            to: Vec::new(),
            reply: None,
            undelivered: Vec::new(),
            changed: None,
        };
        entry(id, GroupEntryContent::Message(message))
    }

    fn entry(id: u64, content: GroupEntryContent) -> GroupEntry {
        GroupEntry {
            id,
            at: id,
            content,
        }
    }

    fn state(dev: AgentState) -> GroupState {
        let member = |name: &str, pane, leader, state| GroupMemberState {
            name: name.into(),
            role: name.into(),
            leader,
            pane: PaneId::from_u64(pane),
            agent: AgentKind::Claude,
            state,
            detail: None,
            activity: None,
            since: None,
            waiting: 0,
            awaited: false,
        };
        GroupState {
            team: "pair".into(),
            members: vec![
                member("lead", 1, true, AgentState::Idle),
                member("dev", 2, false, dev),
            ],
            roles: Vec::new(),
            max_members: 2,
            queue: Vec::new(),
            paused: None,
            requester: None,
        }
    }

    fn model(entries: Vec<GroupEntry>, earlier: bool) -> GroupModel {
        let mut model = GroupModel::default();
        model.apply(GroupUpdate {
            replace: true,
            earlier,
            entries,
            state: Some(state(AgentState::Idle)),
        });
        model
    }

    fn ids(model: &GroupModel) -> Vec<u64> {
        model.entries().iter().map(|entry| entry.id).collect()
    }

    #[test]
    fn earlier_pages_and_changes_keep_the_order() {
        let user = |id| said(id, SenderKind::User, None, None);
        let mut model = model(vec![user(5), user(6)], true);
        let target = GroupTarget::of(PaneId::from_u64(9), Caller::app(Origin::Desktop));
        let changes = model.apply(GroupUpdate {
            entries: vec![user(2), user(6), user(7)],
            ..GroupUpdate::default()
        });
        assert_eq!(
            changes.entries,
            [6, 7],
            "an entry that is not here stays away"
        );
        let request = model.earlier_page(target).unwrap();
        assert_eq!(request.before, Some(5));
        let page = GroupPage {
            entries: vec![user(1), user(2), user(4)],
            earlier: false,
        };
        assert!(model.take_page(&request, page.clone()));
        assert_eq!(ids(&model), [1, 2, 4, 5, 6, 7]);
        assert!(!model.take_page(&request, page), "asked for before");
        assert_eq!(model.earlier_page(target), None);
    }

    #[test]
    fn a_message_goes_where_the_server_sends_it() {
        let to = |names: &[&str]| Goes::To(names.iter().map(|n| (*n).to_owned()).collect());
        let model = model(
            vec![
                said(1, SenderKind::User, None, None),
                said(2, SenderKind::TeamMember, Some("dev"), None),
                said(3, SenderKind::Agent, Some("builder"), Some(7)),
                said(4, SenderKind::TeamMember, Some("gone"), None),
            ],
            false,
        );
        let text = |text: &str| [MessagePart::Text(text.into())];
        assert_eq!(model.goes(&[], None), to(&["lead"]));
        assert_eq!(model.goes(&text("看一下@dev"), None), to(&["dev"]));
        let goes = |said: &str, entry| model.goes(&text(said), model.reply(entry).as_ref());
        assert_eq!(goes("@all look", 2), Goes::Everyone);
        assert_eq!(goes("why?", 1), to(&["lead"]));
        assert_eq!(goes("why?", 2), to(&["dev"]));
        assert_eq!(goes("why?", 3), to(&["builder"]));
        assert_eq!(goes("why?", 4), to(&["lead"]));
        // One that is not here any more still says whose it is.
        let gone = GroupReply {
            entry: 0,
            author: model.reply(2).unwrap().author,
        };
        assert_eq!(model.goes(&text("why?"), Some(&gone)), to(&["dev"]));
        assert_eq!(GroupModel::default().goes(&text("hi"), None), to(&[]));
    }

    #[test]
    fn a_member_that_is_named_is_a_link() {
        let model = model(Vec::new(), false);
        assert_eq!(
            model.link_names("@dev 和 @all 看 `@dev` @gone"),
            "[@dev](condr-member:dev) 和 [@all](condr-member:) 看 `@dev` @gone"
        );
    }

    #[test]
    fn only_the_last_failure_of_a_member_that_is_stuck_is_tried_again() {
        let failed = |id| {
            let (member, detail) = ("dev".into(), "over the limit".into());
            entry(id, GroupEntryContent::Failed { member, detail })
        };
        let mut model = model(vec![failed(1), failed(2)], false);
        assert_eq!(model.retries(2), None, "it went on since");
        model.apply(GroupUpdate {
            state: Some(state(AgentState::Error)),
            ..GroupUpdate::default()
        });
        assert_eq!(model.retries(1), None);
        assert_eq!(model.retries(2), Some(PaneId::from_u64(2)));
    }
}
