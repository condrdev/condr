//! The rules of one group chat (ADR 0120): who a message goes to, what waits for whom, when a
//! Member is woken and what its answer leads to. Nothing here waits or touches a Chat: each
//! method takes one thing that happened, and [`Group::settle`] says what is to be done.

use super::brief;
use condr_core::chat::{MAX_QUEUED_MESSAGES, RequestOutcome, SHOWN_QUEUED_TEXT_BYTES, plain_text};
use condr_core::chat::{MessageId, MessagePart, Sender, SenderKind, TurnId, TurnOutcome, cut_text};
use condr_core::group::{
    GroupActivity, GroupChange, GroupEntry, GroupEntryContent, GroupMemberState, GroupMessage,
    GroupPause, GroupQueued, GroupRecord, GroupReply, GroupRole, GroupState, Hand,
    MAX_BACKGROUND_CHARS, MAX_WAKES, MemberRecord, NAMES_APART, NO_REPLY, Named, Waiting, Wake,
    mentions, named_in, write_wake,
};
use condr_core::protocol::{Failure, kind};
use condr_core::{
    AgentKind, AgentSnapshot, AgentState, GroupMember, MAX_TEAM_MESSAGE_BYTES, PaneId, Team,
    bound_detail,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// What its Members' messages call the person.
const USER: &str = "user";

/// What is to be done to a Member's Chat, in this order.
#[derive(Debug, PartialEq)]
pub(super) enum Effect {
    Give {
        pane: PaneId,
        id: MessageId,
        parts: Vec<MessagePart>,
        steer: bool,
    },
    /// Takes a message it was given out of its Chat's queue.
    TakeBack {
        pane: PaneId,
        id: MessageId,
    },
    Interrupt {
        pane: PaneId,
        by: Sender,
    },
    /// Reads its conversation, which says what a Turn cut off by a restart came to.
    Load {
        pane: PaneId,
    },
    /// Goes on as Continue does in its Chat, and tells [`Group::went_on`].
    GoOn {
        pane: PaneId,
    },
}

/// What a group sees of a Member's Chat.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::server) struct View {
    pub(in crate::server) state: AgentState,
    pub(in crate::server) detail: Option<String>,
    /// A Turn is under way or about to be, or something in it waits.
    pub(in crate::server) busy: bool,
    /// A Turn is under way.
    pub(in crate::server) working: bool,
    /// What comes into its queue waits there, unless someone sends.
    pub(in crate::server) paused: bool,
    /// A message sent now joins the Turn under way.
    pub(in crate::server) steers: bool,
    /// It cannot run until someone deals with why, or sends once more.
    pub(in crate::server) problem: bool,
    /// A restart of the Server cut off its Turn.
    pub(in crate::server) cut: bool,
    /// Its conversation is read, or cannot be.
    pub(in crate::server) loaded: bool,
    /// Since when its oldest Request waits.
    pub(in crate::server) asked_at: Option<u64>,
    pub(in crate::server) activity: Option<GroupActivity>,
    pub(in crate::server) since: Option<u64>,
    /// How many conversations it had and how often this one was compacted, both since the
    /// Server started.
    pub(in crate::server) conversation: (u64, u64),
    /// What became of the messages it was asked about.
    pub(in crate::server) hands: Vec<(MessageId, HandState)>,
    /// The Turn its Agent began by itself right after the one it was asked about, once over.
    pub(in crate::server) after: Option<Ended>,
    /// Its last Turn, should a message the person wrote in its Chat have begun it.
    pub(in crate::server) own: Option<(TurnId, TurnOutcome)>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            state: AgentState::Idle,
            detail: None,
            busy: false,
            working: false,
            paused: false,
            steers: false,
            problem: false,
            cut: false,
            loaded: false,
            asked_at: None,
            activity: None,
            since: None,
            conversation: (0, 0),
            hands: Vec::new(),
            after: None,
            own: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::server) enum HandState {
    /// In its Chat's queue.
    Waiting,
    /// Only the Chat's next process can tell, and there is none.
    Unknown,
    UnderWay,
    Ended(Ended),
    /// The Chat has it no longer: taken back, or gone with `/clear`.
    Gone,
}

impl HandState {
    /// Nobody has it until its Chat runs again.
    fn waits(&self) -> bool {
        matches!(self, Self::Waiting | Self::Unknown)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::server) struct Ended {
    pub(in crate::server) turn: TurnId,
    pub(in crate::server) outcome: TurnOutcome,
    pub(in crate::server) detail: Option<String>,
    pub(in crate::server) answer: Option<String>,
    pub(in crate::server) changed: Option<GroupChange>,
    /// Who interrupted it.
    pub(in crate::server) by: Option<Sender>,
}

/// A message on its way into the group.
pub(super) struct Saying {
    pub(super) id: MessageId,
    pub(super) from: Sender,
    /// The Pane of an Agent from outside.
    pub(super) pane: Option<PaneId>,
    pub(super) parts: Vec<MessagePart>,
    pub(super) to: Vec<String>,
    pub(super) reply_to: Option<u64>,
    pub(super) steer: bool,
    /// It was said in another group, whose Members it names.
    pub(super) forwarded: bool,
}

#[derive(Debug, PartialEq)]
pub(super) struct Said {
    pub(super) to: Vec<String>,
    pub(super) queued: bool,
}

struct Member {
    pane: PaneId,
    name: String,
    role: String,
    leader: bool,
    agent: AgentKind,
    kept: MemberRecord,
    view: View,
    /// [`View::conversation`] as it was last.
    told: Option<(u64, u64)>,
    /// A restart caught what it was given, and nobody has gone on since.
    frozen: bool,
    /// Someone has, and its conversation is being read.
    resuming: bool,
    /// The person spoke, or someone went on, since its last Turn came to nothing.
    excused: bool,
    /// The Turn it answered last, and what that answered.
    after: Option<(TurnId, Vec<Waiting>)>,
}

impl Member {
    fn under_way(&self) -> bool {
        let mut hands = self.kept.hands.iter();
        !self.frozen && hands.any(|hand| !hand.cut && !self.rests(hand))
    }

    /// Its Chat was interrupted before the Agent read `hand`, as far as anyone knows, and it
    /// waits there.
    fn rests(&self, hand: &Hand) -> bool {
        let view = &self.view;
        let waits = |(id, state): &(MessageId, HandState)| *id == hand.id && state.waits();
        view.paused && !view.working && !view.problem && view.hands.iter().any(waits)
    }

    fn state(&self) -> AgentState {
        match self.view.state {
            // What a restart did is the group's to say.
            AgentState::Error if self.frozen => AgentState::Idle,
            // Its Chat has not begun with it.
            AgentState::Error if self.under_way() && !self.view.problem => AgentState::Working,
            AgentState::Idle | AgentState::Done if self.under_way() => AgentState::Working,
            // Whether it was looked at is the group's as well.
            AgentState::Done => AgentState::Idle,
            state => state,
        }
    }

    /// Its Chat was interrupted, and runs what comes, or waits in it already, once someone has
    /// it go on.
    fn held(&self) -> bool {
        let View {
            paused, working, ..
        } = self.view;
        let held = paused && !working && (self.has_unread() || !self.excused);
        held && !self.frozen && !self.under_way()
    }

    /// Its Chat has what it runs before anything else.
    fn has_unread(&self) -> bool {
        self.view.busy || self.kept.hands.iter().any(|hand| self.rests(hand))
    }

    /// It failed, and the person may not know.
    fn fails(&self) -> bool {
        self.kept.failed.is_some() && self.state() == AgentState::Error
    }

    /// [`View::detail`], while it says something of [`Self::state`].
    fn detail(&self) -> Option<&String> {
        let said = matches!(self.state(), AgentState::Blocked | AgentState::Error);
        self.view.detail.as_ref().filter(|_| said)
    }

    /// Whether it can be given what waits for it, which lets its Chat run again, or try once
    /// more, when the person is among those who wrote it.
    fn takes(&self, from_user: bool) -> bool {
        let rests = !self.view.busy && (!self.view.paused || self.excused);
        let stopped = from_user && self.view.paused && !self.view.working;
        let stuck = from_user && self.view.problem && !self.view.working;
        !self.frozen && (stuck || !self.under_way() && (rests || stopped))
    }
}

/// Who wrote a message, as far as an answer to it goes.
enum Author {
    User,
    Member(usize),
    Outside(PaneId),
    /// A Member that left, or an Agent whose Pane is not known.
    Gone,
}

/// Who a message goes to.
#[derive(Default)]
struct Recipients {
    members: Vec<usize>,
    outside: Vec<PaneId>,
}

pub(super) struct Group {
    team: Team,
    requester: Option<PaneId>,
    members: Vec<Member>,
    numbers: BTreeMap<String, u32>,
    queue: Vec<GroupQueued>,
    outside: BTreeMap<PaneId, Vec<u64>>,
    paused: Option<GroupPause>,
    wakes: u32,
    asked: bool,
    answered: bool,
    /// The person's message was answered, and nobody has worked since.
    done: bool,
    /// How often a Member failed.
    failures: u64,
    /// shortcut: every entry stays in memory while the group is open; read older ones from the
    /// store once a group says megabytes.
    entries: Vec<(u64, GroupEntry)>,
    /// What [`Self::changes`] counts.
    revision: u64,
    effects: Vec<Effect>,
    /// Milliseconds since the Unix epoch.
    pub(super) now: u64,
    /// The Workspace's Task, its title and the file that has it, for the Leader.
    pub(super) task: Option<(String, PathBuf)>,
}

impl Group {
    /// A Team at work from now on, with a Member for each of its Roles.
    pub(super) fn open(
        team: Team,
        requester: Option<PaneId>,
        members: &[GroupMember],
        now: u64,
    ) -> Self {
        let record = GroupRecord {
            requester,
            members: BTreeMap::new(),
            numbers: team.roles.iter().map(|r| (r.name.clone(), 1)).collect(),
            queue: Vec::new(),
            outside: BTreeMap::new(),
            paused: None,
            wakes: 0,
            asked: false,
            answered: false,
            team,
        };
        Self::restore(record, Vec::new(), members, now)
    }

    /// Takes one back as the store kept it: nothing goes on by itself.
    pub(super) fn restore(
        record: GroupRecord,
        mut entries: Vec<GroupEntry>,
        members: &[GroupMember],
        now: u64,
    ) -> Self {
        entries.sort_by_key(|entry| entry.id);
        let mut kept = record.members;
        let members: Vec<Member> = members
            .iter()
            .map(|member| {
                let record = kept.remove(&member.pane());
                let known = record.is_some();
                let mut member = member_of(member, record.unwrap_or_default());
                if known {
                    // What its Chat failed at before is counted already, or was seen.
                    member.view.state = AgentState::Error;
                }
                member
            })
            .collect();
        let failures = members.iter().filter_map(|member| member.kept.failed).max();
        // An Agent from outside hears what waits for it once it is there again.
        let waits = !record.queue.is_empty()
            || members
                .iter()
                .any(|m| m.frozen || !m.kept.waiting.is_empty());
        Self {
            team: record.team,
            requester: record.requester,
            members,
            numbers: record.numbers,
            queue: record.queue,
            outside: record.outside,
            paused: record.paused.or(waits.then_some(GroupPause::Restarted)),
            wakes: record.wakes,
            asked: record.asked,
            answered: record.answered,
            done: false,
            failures: failures.unwrap_or(0),
            entries: entries.into_iter().map(|entry| (0, entry)).collect(),
            revision: 0,
            effects: Vec::new(),
            now,
            task: None,
        }
    }

    pub(super) fn record(&self) -> GroupRecord {
        GroupRecord {
            team: self.team.clone(),
            requester: self.requester,
            members: (self.members.iter())
                .map(|member| (member.pane, member.kept.clone()))
                .collect(),
            numbers: self.numbers.clone(),
            queue: self.queue.clone(),
            outside: self.outside.clone(),
            paused: self.paused,
            wakes: self.wakes,
            asked: self.asked,
            answered: self.answered,
        }
    }

    // What it says.

    pub(super) fn team(&self) -> &str {
        &self.team.name
    }

    pub(super) fn requester(&self) -> Option<PaneId> {
        self.requester
    }

    /// Whether the Agent in `pane` is from outside and has to do with it.
    pub(super) fn knows(&self, pane: PaneId) -> bool {
        self.at(pane).is_some() || self.outsiders().contains(&pane)
    }

    /// The uploaded images its messages name, those that wait too.
    pub(super) fn images(&self) -> impl Iterator<Item = &str> {
        let said = self.entries().filter_map(|entry| match &entry.content {
            GroupEntryContent::Message(message) => Some(message),
            _ => None,
        });
        let messages = said.chain(self.queue.iter().map(|queued| &queued.message));
        messages.flat_map(|message| {
            message.parts.iter().filter_map(|part| match part {
                MessagePart::Image(image) => Some(image.id.as_str()),
                _ => None,
            })
        })
    }

    pub(super) fn panes(&self) -> impl Iterator<Item = PaneId> + '_ {
        self.members.iter().map(|member| member.pane)
    }

    /// What [`View::hands`] and [`View::after`] are asked about.
    pub(super) fn asks(&self, pane: PaneId) -> (Vec<MessageId>, Option<TurnId>) {
        let Some(at) = self.at(pane) else {
            return (Vec::new(), None);
        };
        let member = &self.members[at];
        let hands = member.kept.hands.iter().filter(|hand| !hand.cut);
        let after = member.after.as_ref().map(|(turn, _)| turn.clone());
        (hands.map(|hand| hand.id).collect(), after)
    }

    /// Every entry, oldest first.
    pub(super) fn entries(&self) -> impl DoubleEndedIterator<Item = &GroupEntry> {
        self.entries.iter().map(|(_, entry)| entry)
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    /// The entries that are new or changed since `revision`, oldest first, each with its own.
    pub(super) fn changes(&self, revision: u64) -> impl Iterator<Item = &(u64, GroupEntry)> {
        let changed = self.entries.iter();
        changed.filter(move |(changed, _)| *changed > revision)
    }

    pub(super) fn state(&self) -> GroupState {
        GroupState {
            team: self.team.name.clone(),
            members: self.members.iter().map(|m| self.member_state(m)).collect(),
            roles: (self.team.roles.iter())
                .map(|role| GroupRole {
                    name: role.name.clone(),
                    agent: role.agent,
                    description: role.description.clone(),
                })
                .collect(),
            max_members: self.team.places() as u32,
            queue: (self.unread().chain(self.queue.iter().cloned()))
                .map(shown)
                .collect(),
            paused: self.pause(),
            requester: self.requester,
        }
    }

    pub(super) fn member(&self, pane: PaneId) -> Option<GroupMemberState> {
        Some(self.member_state(&self.members[self.at(pane)?]))
    }

    pub(super) fn named_state(&self, name: &str) -> Option<GroupMemberState> {
        Some(self.member_state(&self.members[self.named(name)?]))
    }

    fn member_state(&self, member: &Member) -> GroupMemberState {
        let view = &member.view;
        let queued = (self.queue.iter())
            .filter(|queued| queued.message.to.contains(&member.name))
            .count();
        let hands = member.kept.hands.iter().flat_map(|hand| &hand.messages);
        let mut unanswered = hands.chain(&member.kept.waiting);
        GroupMemberState {
            name: member.name.clone(),
            role: member.role.clone(),
            leader: member.leader,
            pane: member.pane,
            agent: member.agent,
            state: member.state(),
            detail: member.detail().cloned(),
            activity: view.activity.clone(),
            since: view.since,
            waiting: (member.kept.waiting.len() + queued) as u32,
            awaited: unanswered.any(|waiting| self.is_from_user(waiting)),
        }
    }

    /// The group as one Agent, which is all that who does not watch it is told.
    pub(super) fn snapshot(&self) -> AgentSnapshot {
        let in_state = |state| self.members.iter().filter(move |m| m.state() == state);
        let named = |member: &Member| {
            let detail = match member.detail() {
                Some(detail) => format!("{}: {detail}", member.name),
                None => member.name.clone(),
            };
            bound_detail(&detail)
        };
        let blocked = in_state(AgentState::Blocked).min_by_key(|m| m.view.asked_at);
        let failed = self.members.iter().filter(|member| member.fails());
        let failed = failed.max_by_key(|member| member.kept.failed);
        let (state, detail) = if let Some(member) = blocked {
            (AgentState::Blocked, named(member))
        } else if let Some(member) = failed {
            (AgentState::Error, named(member))
        } else if self.pause().is_some() {
            (AgentState::Blocked, None)
        } else if in_state(AgentState::Working).next().is_some() {
            let names: Vec<&str> = in_state(AgentState::Working)
                .map(|member| member.name.as_str())
                .collect();
            (AgentState::Working, bound_detail(&names.join(NAMES_APART)))
        } else if self.done {
            (AgentState::Done, None)
        } else {
            (AgentState::Idle, None)
        };
        AgentSnapshot {
            session_id: None,
            kind: self.leader().agent,
            state,
            detail,
        }
    }

    fn leader(&self) -> &Member {
        let mut members = self.members.iter();
        members
            .find(|member| member.leader)
            .expect("the Leader stays as long as the group")
    }

    fn at(&self, pane: PaneId) -> Option<usize> {
        self.members.iter().position(|member| member.pane == pane)
    }

    fn named(&self, name: &str) -> Option<usize> {
        self.members.iter().position(|member| member.name == name)
    }

    fn entry(&self, id: u64) -> Option<&GroupEntry> {
        let at = self
            .entries
            .binary_search_by_key(&id, |(_, entry)| entry.id);
        Some(&self.entries[at.ok()?].1)
    }

    fn message(&self, id: u64) -> Option<&GroupMessage> {
        match &self.entry(id)?.content {
            GroupEntryContent::Message(message) => Some(message),
            _ => None,
        }
    }

    fn author(&self, message: &GroupMessage) -> Author {
        match message.from.kind {
            SenderKind::User => Author::User,
            SenderKind::TeamMember => {
                let member = message
                    .from
                    .name
                    .as_deref()
                    .and_then(|name| self.named(name));
                member.map_or(Author::Gone, Author::Member)
            }
            _ => message.pane.map_or(Author::Gone, Author::Outside),
        }
    }

    /// What the person or an Agent from outside said that every Member it is for waits with,
    /// as Stop all leaves it.
    fn unread(&self) -> impl Iterator<Item = GroupQueued> + '_ {
        let mut waiting: Vec<u64> = (self.members.iter())
            .flat_map(|member| member.kept.waiting.iter().map(|waiting| waiting.entry))
            .collect();
        waiting.sort_unstable();
        waiting.dedup();
        let waiting = waiting.into_iter().filter_map(|id| self.entry(id));
        waiting.filter_map(|entry| match &entry.content {
            GroupEntryContent::Message(message)
                if message.from.kind != SenderKind::TeamMember
                    && message
                        .to
                        .iter()
                        .all(|name| self.waits_with(name, entry.id)) =>
            {
                Some(GroupQueued {
                    at: entry.at,
                    message: message.clone(),
                })
            }
            _ => None,
        })
    }

    fn waits_with(&self, name: &str, entry: u64) -> bool {
        let member = self.named(name).map(|at| &self.members[at]);
        member.is_some_and(|member| member.kept.waiting.iter().any(|w| w.entry == entry))
    }

    fn is_from_user(&self, waiting: &Waiting) -> bool {
        let message = self.message(waiting.entry);
        message.is_some_and(|message| message.from.kind == SenderKind::User)
    }

    // What happens to it.

    fn push(&mut self, content: GroupEntryContent) -> u64 {
        let id = self.entries.last().map_or(1, |(_, entry)| entry.id + 1);
        self.revision += 1;
        let entry = GroupEntry {
            id,
            at: self.now,
            content,
        };
        self.entries.push((self.revision, entry));
        id
    }

    fn undelivered(&mut self, id: u64, name: &str) {
        let Ok(at) = self
            .entries
            .binary_search_by_key(&id, |(_, entry)| entry.id)
        else {
            return;
        };
        let (revision, entry) = &mut self.entries[at];
        if let GroupEntryContent::Message(message) = &mut entry.content
            && !message.undelivered.iter().any(|other| other == name)
        {
            message.undelivered.push(name.to_owned());
            self.revision += 1;
            *revision = self.revision;
        }
    }

    /// Who `to` and the `@`s in `text` name.
    fn recipients(
        &self,
        to: &[String],
        text: &str,
        but: Option<usize>,
    ) -> Result<(Recipients, bool), Failure> {
        let mut recipients = Recipients::default();
        // Naming the person is naming someone, who reads it all the same.
        let mut anyone = false;
        let add = |members: &mut Vec<usize>, at: usize| {
            if Some(at) != but && !members.contains(&at) {
                members.push(at);
            }
        };
        for name in to {
            anyone = true;
            match name.trim_start_matches('@') {
                USER => {}
                "requester" if self.named("requester").is_none() => {
                    let pane = self.requester.ok_or_else(|| no_member("requester"))?;
                    if !recipients.outside.contains(&pane) {
                        recipients.outside.push(pane);
                    }
                }
                "leader" => {
                    let leader = self.members.iter().position(|member| member.leader);
                    add(&mut recipients.members, leader.expect("one leads"));
                }
                "all" if self.named("all").is_none() => {
                    (0..self.members.len()).for_each(|at| add(&mut recipients.members, at));
                }
                name => {
                    let at = self.named(name).ok_or_else(|| no_member(name))?;
                    add(&mut recipients.members, at);
                }
            }
        }
        let names: Vec<&str> = self.members.iter().map(|m| m.name.as_str()).collect();
        for mention in mentions(text, names) {
            match mention.who {
                Named::Everyone => {
                    (0..self.members.len()).for_each(|at| add(&mut recipients.members, at));
                }
                Named::Member(name) => {
                    let at = self.named(&name).expect("it was asked for these");
                    add(&mut recipients.members, at);
                }
            }
            anyone = true;
        }
        Ok((recipients, anyone))
    }

    fn names(&self, recipients: &Recipients) -> Vec<String> {
        let members = recipients.members.iter();
        let mut names: Vec<String> = members.map(|at| self.members[*at].name.clone()).collect();
        names.extend(
            recipients
                .outside
                .iter()
                .map(|pane| self.outside_name(*pane)),
        );
        names
    }

    /// What an Agent from outside is called, with its Pane where another has that name.
    fn outside_name(&self, pane: PaneId) -> String {
        let name = self.own_name(pane);
        let mut others = self.outsiders().into_iter().filter(|other| *other != pane);
        if self.named(&name).is_some() || others.any(|other| self.own_name(other) == name) {
            return with_pane(&name, pane);
        }
        name
    }

    /// The Panes of the Agents from outside that it knows.
    fn outsiders(&self) -> BTreeSet<PaneId> {
        let messages = self.entries().filter_map(|entry| match &entry.content {
            GroupEntryContent::Message(message) => message.pane,
            _ => None,
        });
        let queued = self.queue.iter().filter_map(|queued| queued.message.pane);
        messages.chain(queued).chain(self.requester).collect()
    }

    /// As its own last message has it.
    fn own_name(&self, pane: PaneId) -> String {
        let messages = self
            .entries()
            .rev()
            .filter_map(|entry| match &entry.content {
                GroupEntryContent::Message(message) => Some(message),
                _ => None,
            });
        let queued = self.queue.iter().map(|queued| &queued.message);
        messages
            .chain(queued)
            .find(|message| message.pane == Some(pane))
            .and_then(|message| message.from.name.clone())
            .unwrap_or_else(|| "requester".into())
    }

    fn outside_named(&self, name: &str) -> Option<PaneId> {
        // One of that name may have come since.
        let mut panes = self.outsiders().into_iter();
        panes.find(|pane| {
            let own = self.own_name(*pane);
            own == name || with_pane(&own, *pane) == name
        })
    }

    /// The one way in for a message. The same id again changes nothing.
    pub(super) fn say(&mut self, saying: Saying) -> Result<Said, Failure> {
        let Saying {
            id,
            from,
            pane,
            parts,
            to,
            reply_to,
            steer,
            forwarded,
        } = saying;
        if let Some(said) = self.said(id) {
            return Ok(said);
        }
        let text = plain_text(&parts);
        let image = |part: &MessagePart| matches!(part, MessagePart::Image(_));
        if text.trim().is_empty() && !parts.iter().any(image) {
            return Err(Failure::new(kind::INVALID_MESSAGE, "the message is empty"));
        }
        if text.len() > MAX_TEAM_MESSAGE_BYTES {
            let why = "a message is at most 1 MiB";
            return Err(Failure::new(kind::INVALID_MESSAGE, why));
        }
        let me = (from.kind == SenderKind::TeamMember)
            .then(|| self.named(from.name.as_deref()?))
            .flatten();
        let replied = reply_to.map(|entry| -> Result<_, Failure> {
            let message = self.message(entry).ok_or_else(|| {
                let why = format!("the group has no message {entry}");
                Failure::new(kind::MESSAGE_NOT_FOUND, why)
            })?;
            Ok((message.from.clone(), self.author(message)))
        });
        let replied = replied.transpose()?;
        let names = if forwarded {
            String::new()
        } else {
            named_in(&parts)
        };
        let (mut recipients, anyone) = self.recipients(&to, &names, me)?;
        if !anyone {
            let leader = self.members.iter().position(|member| member.leader);
            match replied.as_ref().map(|(_, author)| author) {
                Some(Author::Member(at)) if Some(*at) != me => recipients.members.push(*at),
                Some(Author::Outside(other)) if Some(*other) != pane => {
                    recipients.outside.push(*other);
                }
                _ => recipients
                    .members
                    .extend(leader.filter(|at| Some(*at) != me)),
            }
        }
        let from_user = from.kind == SenderKind::User;
        if from_user {
            self.person_spoke(&recipients.members);
        }
        let message = GroupMessage {
            id,
            pane,
            to: self.names(&recipients),
            reply: reply_to
                .zip(replied)
                .map(|(entry, (author, _))| GroupReply { entry, author }),
            from,
            parts,
            undelivered: Vec::new(),
            changed: None,
        };
        let to = message.to.clone();
        let goes = |at: &usize| {
            let member = &self.members[*at];
            self.paused.is_none() && (member.takes(from_user) || steer && member.view.steers)
        };
        let waits = !recipients.members.is_empty() && !recipients.members.iter().any(goes);
        if me.is_none() && waits {
            if self.queue.len() >= MAX_QUEUED_MESSAGES {
                let why = format!("the group holds {MAX_QUEUED_MESSAGES} messages that wait");
                return Err(Failure::new(kind::QUEUE_FULL, why));
            }
            let at = self.now;
            self.queue.push(GroupQueued { at, message });
            return Ok(Said { to, queued: true });
        }
        let entry = self.put_message(message);
        let waiting = Waiting { entry, asks: true };
        for pane in recipients.outside {
            self.outside.entry(pane).or_default().push(entry);
        }
        for at in recipients.members {
            let member = &self.members[at];
            if steer && self.paused.is_none() && !member.takes(from_user) && member.view.steers {
                self.hand(at, vec![waiting], true);
            } else {
                self.members[at].kept.waiting.push(waiting);
            }
        }
        Ok(Said { to, queued: false })
    }

    fn said(&self, id: MessageId) -> Option<Said> {
        let mut queue = self.queue.iter();
        if let Some(queued) = queue.find(|queued| queued.message.id == id) {
            return Some(Said {
                to: queued.message.to.clone(),
                queued: true,
            });
        }
        self.entries().rev().find_map(|entry| match &entry.content {
            GroupEntryContent::Message(message) if message.id == id => Some(Said {
                to: message.to.clone(),
                queued: false,
            }),
            _ => None,
        })
    }

    fn put_message(&mut self, message: GroupMessage) -> u64 {
        self.answered |= message.from.kind == SenderKind::TeamMember;
        self.push(GroupEntryContent::Message(message))
    }

    /// Whatever held the group up, the person goes on: with `to`, and with the others as soon
    /// as someone asks them.
    fn person_spoke(&mut self, to: &[usize]) {
        self.wakes = 0;
        self.paused = None;
        self.asked = true;
        self.answered = false;
        self.done = false;
        self.seen(to);
        for at in 0..self.members.len() {
            let member = &mut self.members[at];
            member.excused = true;
            if !std::mem::take(&mut member.frozen) {
                continue;
            }
            member.resuming = false;
            self.take_from(at);
            let member = &mut self.members[at];
            let mut cut = false;
            for hand in &mut member.kept.hands {
                cut |= !std::mem::replace(&mut hand.cut, true);
            }
            if cut && !to.contains(&at) {
                let member = member.name.clone();
                let detail = "cut off by a restart of the Server".into();
                self.push(GroupEntryContent::Failed { member, detail });
            }
        }
    }

    /// The person is here, so they know who failed; they wait for `but`.
    fn seen(&mut self, but: &[usize]) {
        for (at, member) in self.members.iter_mut().enumerate() {
            if !but.contains(&at) {
                member.kept.failed = None;
            }
        }
    }

    /// The person does something to the Member in `pane`, which its Chat is about to change by.
    pub(super) fn person_acts_on(&mut self, pane: PaneId) {
        if let Some(at) = self.at(pane) {
            self.seen(&[at]);
        }
    }

    fn fails(&mut self, at: usize) {
        self.failures += 1;
        self.members[at].kept.failed = Some(self.failures);
    }

    /// What its Chat's queue still has waits for the Member here again. Its Agent read none of
    /// it, nor what came with it, so that is told anew.
    fn take_from(&mut self, at: usize) {
        let member = &mut self.members[at];
        let states = &member.view.hands;
        let unread = member.kept.hands.extract_if(.., |hand| {
            let waits = |(id, state): &_| *id == hand.id && *state == HandState::Waiting;
            !hand.cut && states.iter().any(waits)
        });
        let mut messages = Vec::new();
        for hand in unread {
            let (pane, id) = (member.pane, hand.id);
            self.effects.push(Effect::TakeBack { pane, id });
            messages.extend(hand.messages);
        }
        if !messages.is_empty() {
            (member.kept.seen, member.kept.briefed) = (0, false);
            member.kept.waiting.splice(0..0, messages);
        }
    }

    /// Takes back a message no Member was given yet.
    pub(super) fn take_back(&mut self, id: MessageId) -> Result<Vec<MessagePart>, Failure> {
        let queued = self.queue.iter().position(|queued| queued.message.id == id);
        let parts = if let Some(at) = queued {
            self.queue.remove(at).message.parts
        } else {
            let message = self.unread().find(|unread| unread.message.id == id);
            let message = message.ok_or_else(|| {
                let why = "the message does not wait any more";
                Failure::new(kind::MESSAGE_NOT_FOUND, why)
            })?;
            self.drop_unread(message.message)
        };
        if self.paused == Some(GroupPause::Stopped) && !self.waits() {
            self.paused = None;
        }
        Ok(parts)
    }

    /// It stays where it was said, marked as read by none.
    fn drop_unread(&mut self, message: GroupMessage) -> Vec<MessagePart> {
        let of_it = |entry: &&GroupEntry| match &entry.content {
            GroupEntryContent::Message(said) => said.id == message.id,
            _ => false,
        };
        let entry = self.entries().find(of_it).expect("it is one of them").id;
        for name in &message.to {
            let at = self.named(name).expect("it waits with each");
            let waiting = &mut self.members[at].kept.waiting;
            waiting.retain(|waiting| waiting.entry != entry);
            self.undelivered(entry, name);
        }
        message.parts
    }

    /// Why something waits until the person has it go on: the group is paused, or the Chat
    /// it is for.
    fn pause(&self) -> Option<GroupPause> {
        let held = |member: &Member| member.held() && self.waits_for(member);
        let held = self.members.iter().any(held).then_some(GroupPause::Stopped);
        self.paused.or(held)
    }

    fn waits_for(&self, member: &Member) -> bool {
        let for_it = |queued: &GroupQueued| queued.message.to.contains(&member.name);
        !member.kept.waiting.is_empty()
            || self.queue.iter().any(for_it)
            || member.kept.hands.iter().any(|hand| member.rests(hand))
    }

    /// Whether anything was not given to all it is for.
    fn waits(&self) -> bool {
        let mut members = self.members.iter();
        !self.queue.is_empty() || members.any(|member| !member.kept.waiting.is_empty())
    }

    /// Whether something the person said was not.
    fn user_waits(&self) -> bool {
        let from_user = |queued: &GroupQueued| queued.message.from.kind == SenderKind::User;
        let mut waiting = self.members.iter().flat_map(|member| &member.kept.waiting);
        self.queue.iter().any(from_user) || waiting.any(|waiting| self.is_from_user(waiting))
    }

    /// A Member's Chat as it is now.
    pub(super) fn look(&mut self, pane: PaneId, view: View) {
        let Some(at) = self.at(pane) else {
            return;
        };
        let member = &mut self.members[at];
        let mut anew = false;
        if let Some((conversation, compacted)) = member.told.replace(view.conversation) {
            if conversation != view.conversation.0 {
                anew = true;
                member.kept.seen = 0;
                member.kept.briefed = false;
                member.after = None;
            }
            if compacted != view.conversation.1 {
                member.kept.briefed = false;
            }
        }
        if view.paused && !member.view.paused {
            member.excused = false;
        }
        // Its Chat has a message and does not run.
        let stuck = |view: &View| {
            let waits = |(_, state): &(_, HandState)| state.waits();
            let fails = (view.problem || view.paused) && view.state == AgentState::Error;
            fails && view.hands.iter().any(waits)
        };
        let cut = view.cut && !member.kept.cut;
        member.kept.cut = view.cut;
        let fails = !member.frozen && (cut || stuck(&view) && !stuck(&member.view));
        if view.state != AgentState::Error {
            member.kept.failed = None;
        } else if fails || member.view.state != AgentState::Error {
            self.fails(at);
        }
        let member = &mut self.members[at];
        let own = view.own.clone().filter(|_| view.own != member.view.own);
        let was = std::mem::replace(&mut member.view, view);
        match own {
            Some((_, TurnOutcome::Running)) => self.seen(&[at]),
            // The person wrote it there and not here, and waits for the answer all the same.
            Some((turn, TurnOutcome::Completed)) if was.own.is_some_and(|(id, _)| id == turn) => {
                (self.asked, self.answered) = (true, true);
            }
            _ => {}
        }
        let member = &mut self.members[at];
        if member.frozen {
            if member.resuming && member.view.loaded {
                member.resuming = false;
                self.effects.push(Effect::GoOn { pane });
            }
            return;
        }
        if anew {
            self.take_from(at);
        }
        let member = &mut self.members[at];
        let mut over: Vec<(Ended, Vec<Waiting>)> = Vec::new();
        let mut gone = Vec::new();
        for hand in std::mem::take(&mut member.kept.hands) {
            let mut states = member.view.hands.iter();
            let state = states.find(|(id, _)| *id == hand.id && !hand.cut);
            match state.map(|(_, state)| state) {
                Some(HandState::Ended(ended)) => {
                    match over.iter_mut().find(|(other, _)| other.turn == ended.turn) {
                        Some((_, answers)) => answers.extend(hand.messages),
                        None => over.push((ended.clone(), hand.messages)),
                    }
                }
                Some(HandState::Gone) => gone.extend(hand.messages),
                _ => member.kept.hands.push(hand),
            }
        }
        let name = member.name.clone();
        // One it was given since is what it answers from now on.
        let after = match over.is_empty() {
            true => {
                (member.view.after.take()).and_then(|ended| Some((ended, member.after.take()?)))
            }
            false => None,
        };
        let said = self.entries.len();
        for waiting in gone {
            self.undelivered(waiting.entry, &name);
        }
        for (ended, answers) in over {
            self.ended(at, ended, answers, false);
        }
        if let Some((ended, (_, answers))) = after {
            self.ended(at, ended, answers, true);
        }
        let mut new = self.entries[said..].iter().map(|(_, entry)| &entry.content);
        if fails && !new.any(|new| matches!(new, GroupEntryContent::Failed { .. })) {
            let detail = self.members[at].view.detail.clone().unwrap_or_default();
            self.push(GroupEntryContent::Failed {
                member: name,
                detail,
            });
        }
    }

    /// A Turn that `answers` began is over, or the one after it that its Agent began by itself.
    fn ended(&mut self, at: usize, ended: Ended, answers: Vec<Waiting>, by_itself: bool) {
        let member = self.members[at].name.clone();
        let text = ended.answer.as_deref().unwrap_or_default().trim();
        let completed = match ended.outcome {
            TurnOutcome::Completed => true,
            // Its CLI's record does not say.
            TurnOutcome::Unknown => !text.is_empty(),
            _ => false,
        };
        if completed {
            if !text.is_empty() && text != NO_REPLY {
                self.answer(at, text, &answers, ended.changed);
            } else if !by_itself && answers.iter().any(|w| w.asks && self.is_from_user(w)) {
                self.answered = true;
                self.push(GroupEntryContent::Silent { member });
            }
            self.members[at].after = Some((ended.turn, answers));
        } else if ended.outcome == TurnOutcome::Interrupted {
            let (member, by) = (Some(member), ended.by);
            self.push(GroupEntryContent::Stopped { member, by });
        } else {
            self.cut(at, answers, ended.detail);
        }
    }

    /// What `messages` began came to nothing, and the person may have it go on.
    fn cut(&mut self, at: usize, messages: Vec<Waiting>, detail: Option<String>) {
        let member = &mut self.members[at];
        member.kept.hands.push(Hand {
            id: MessageId::from_uuid(uuid::Uuid::new_v4()),
            messages,
            cut: true,
        });
        let (member, detail) = (member.name.clone(), detail.unwrap_or_default());
        self.push(GroupEntryContent::Failed { member, detail });
    }

    /// What a Member says in the end goes to whoever asked it and whoever it names.
    fn answer(&mut self, at: usize, text: &str, answers: &[Waiting], changed: Option<GroupChange>) {
        let mut to = Recipients::default();
        let mut reply = None;
        for waiting in answers.iter().filter(|waiting| waiting.asks) {
            let Some(message) = self.message(waiting.entry) else {
                continue;
            };
            reply = Some(GroupReply {
                entry: waiting.entry,
                author: message.from.clone(),
            });
            match self.author(message) {
                Author::Member(asker) if !to.members.contains(&asker) => to.members.push(asker),
                Author::Outside(pane) if !to.outside.contains(&pane) => to.outside.push(pane),
                _ => {}
            }
        }
        let named = self.recipients(&[], text, Some(at));
        let (named, _) = named.expect("only a name in `to` can be wrong");
        for other in &named.members {
            if !to.members.contains(other) {
                to.members.push(*other);
            }
        }
        let entry = self.put_message(GroupMessage {
            id: MessageId::from_uuid(uuid::Uuid::new_v4()),
            from: self.sender(at),
            pane: None,
            parts: vec![MessagePart::Text(text.to_owned())],
            to: self.names(&to),
            reply,
            undelivered: Vec::new(),
            changed,
        });
        for pane in to.outside {
            self.outside.entry(pane).or_default().push(entry);
        }
        for other in to.members {
            let asks = named.members.contains(&other);
            let waiting = Waiting { entry, asks };
            self.members[other].kept.waiting.push(waiting);
        }
    }

    fn sender(&self, at: usize) -> Sender {
        Sender {
            kind: SenderKind::TeamMember,
            name: Some(self.members[at].name.clone()),
            origin: condr_core::chat::Origin::Server,
        }
    }

    /// Someone answered a Request of a Turn the group began.
    pub(super) fn request_answered(
        &mut self,
        pane: PaneId,
        request: String,
        outcome: RequestOutcome,
        by: Sender,
    ) {
        let Some(at) = self.at(pane).filter(|at| self.members[*at].under_way()) else {
            return;
        };
        let member = self.members[at].name.clone();
        self.push(GroupEntryContent::Answered {
            member,
            request,
            outcome,
            by,
        });
    }

    /// Its Chat did not take what it was given.
    pub(super) fn refused(&mut self, pane: PaneId, id: MessageId, why: String) {
        let Some(at) = self.at(pane) else {
            return;
        };
        let hands = &mut self.members[at].kept.hands;
        if let Some(index) = hands.iter().position(|hand| hand.id == id) {
            let messages = hands.remove(index).messages;
            self.cut(at, messages, Some(why));
        }
    }

    /// Someone had a Member go on, here or in its Chat: as the message `id`, or with what its
    /// Chat had already.
    pub(super) fn went_on(&mut self, pane: PaneId, id: Option<MessageId>) {
        let Some(at) = self.at(pane) else {
            return;
        };
        let member = &mut self.members[at];
        member.excused = true;
        let frozen = std::mem::take(&mut member.frozen);
        member.resuming = false;
        let Some(id) = id else {
            return;
        };
        // What its Chat still has in its queue is answered by itself.
        let queued = |hand: &Hand| {
            let mut states = member.view.hands.iter();
            states.any(|(id, state)| *id == hand.id && *state == HandState::Waiting)
        };
        let (cut, mut hands): (Vec<Hand>, Vec<Hand>) = std::mem::take(&mut member.kept.hands)
            .into_iter()
            .partition(|hand| hand.cut || frozen && !queued(hand));
        if !cut.is_empty() {
            let messages = cut.into_iter().flat_map(|hand| hand.messages).collect();
            hands.push(Hand {
                id,
                messages,
                cut: false,
            });
        }
        member.kept.hands = hands;
    }

    /// Nothing is left that a Member was given and can go on with.
    pub(super) fn cannot_go_on(&mut self, pane: PaneId, why: String) {
        let Some(at) = self.at(pane) else {
            return;
        };
        let member = &mut self.members[at];
        member.frozen = false;
        member.resuming = false;
        let hands = std::mem::take(&mut member.kept.hands);
        let messages = hands.into_iter().flat_map(|hand| hand.messages).collect();
        self.cut(at, messages, Some(why));
        self.fails(at);
    }

    /// Interrupts every Member. What they had waiting for each other is void; what the person
    /// or an Agent from outside said waits.
    pub(super) fn stop(&mut self, by: Sender) {
        if by.kind == SenderKind::User {
            self.seen(&[]);
        }
        let mut stopped = false;
        for at in 0..self.members.len() {
            let member = &self.members[at];
            stopped |= member.view.working || member.kept.hands.iter().any(|hand| !hand.cut);
            self.take_from(at);
            let member = &mut self.members[at];
            // One that began is interrupted.
            member.kept.hands.retain(|hand| hand.cut);
            member.after = None;
            (member.frozen, member.resuming) = (false, false);
            self.effects.push(Effect::Interrupt {
                pane: member.pane,
                by: by.clone(),
            });
            let waiting = std::mem::take(&mut member.kept.waiting);
            let name = member.name.clone();
            let (stays, void): (Vec<Waiting>, Vec<Waiting>) = waiting
                .into_iter()
                .partition(|waiting| !self.is_from_member(waiting));
            self.members[at].kept.waiting = stays;
            stopped |= !void.is_empty();
            for waiting in void {
                self.undelivered(waiting.entry, &name);
            }
        }
        if stopped {
            let (member, by) = (None, Some(by));
            self.push(GroupEntryContent::Stopped { member, by });
        }
        self.asked &= self.user_waits();
        self.paused = self.waits().then_some(GroupPause::Stopped);
    }

    fn is_from_member(&self, waiting: &Waiting) -> bool {
        let message = self.message(waiting.entry);
        message.is_some_and(|message| message.from.kind == SenderKind::TeamMember)
    }

    /// Lets a paused group go on.
    pub(super) fn go_on(&mut self, by: &Sender) -> Result<(), Failure> {
        if self.pause().is_none() {
            let why = "the group is not paused";
            return Err(Failure::new(kind::NOTHING_TO_CONTINUE, why));
        }
        self.paused = None;
        self.wakes = 0;
        if by.kind == SenderKind::User {
            self.seen(&[]);
        }
        // With what its own queue has, and then with what waits here.
        let busy = self.members.iter();
        let busy = busy.filter(|it| it.held() && it.has_unread() && self.waits_for(it));
        let busy = busy.map(|member| Effect::GoOn { pane: member.pane });
        let busy: Vec<Effect> = busy.collect();
        self.effects.extend(busy);
        for member in &mut self.members {
            member.excused = true;
            if member.frozen {
                member.resuming = !member.view.loaded;
                let pane = member.pane;
                self.effects.push(match member.resuming {
                    true => Effect::Load { pane },
                    false => Effect::GoOn { pane },
                });
            }
        }
        Ok(())
    }

    /// What the next Member of `role` is called, or why there is none.
    pub(super) fn next_name(&self, role: &str) -> Result<String, Failure> {
        let roles: Vec<&str> = self.team.roles.iter().map(|r| r.name.as_str()).collect();
        if !roles.contains(&role) {
            let why = format!("no Role {role}; the Team has {}", roles.join(", "));
            return Err(Failure::new(kind::ROLE_NOT_FOUND, why));
        }
        if self.members.len() >= self.team.places() {
            let why = format!("the Team takes {} Members", self.team.places());
            return Err(Failure::new(kind::TEAM_FULL, why));
        }
        Ok(match self.numbers.get(role) {
            None => role.to_owned(),
            Some(last) => format!("{role}-{}", last + 1),
        })
    }

    pub(super) fn role(&self, name: &str) -> Option<&condr_core::Role> {
        self.team.role(name)
    }

    pub(super) fn joined(&mut self, member: &GroupMember) {
        *self.numbers.entry(member.role.clone()).or_insert(0) += 1;
        self.members
            .push(member_of(member, MemberRecord::default()));
        self.push(GroupEntryContent::Joined {
            member: member.name.clone(),
            role: member.role.clone(),
        });
    }

    /// A Member left, or the Pane of an Agent from outside closed.
    pub(super) fn left(&mut self, pane: PaneId) {
        if self.requester == Some(pane) {
            self.requester = None;
        }
        self.outside.remove(&pane);
        let Some(at) = self.at(pane) else {
            self.forget_outsider(pane);
            return;
        };
        let member = self.members.remove(at);
        for waiting in &member.kept.waiting {
            self.undelivered(waiting.entry, &member.name);
        }
        for queued in &mut self.queue {
            queued.message.to.retain(|name| *name != member.name);
        }
        // What was only for it is the Leader's.
        let leader = self.leader().name.clone();
        for queued in self.queue.iter_mut().filter(|q| q.message.to.is_empty()) {
            queued.message.to.push(leader.clone());
        }
        let member = member.name;
        self.push(GroupEntryContent::Left { member });
    }

    /// Nothing said to it would arrive any more, so a reply to it is for the Leader.
    fn forget_outsider(&mut self, pane: PaneId) {
        let messages = self.queue.iter_mut().map(|queued| &mut queued.message);
        for message in messages.filter(|message| message.pane == Some(pane)) {
            message.pane = None;
        }
        for (revision, entry) in &mut self.entries {
            if let GroupEntryContent::Message(message) = &mut entry.content
                && message.pane == Some(pane)
            {
                message.pane = None;
                self.revision += 1;
                *revision = self.revision;
            }
        }
    }

    // What follows from it.

    /// Gives every Member that can take it what waits for it.
    pub(super) fn settle(&mut self) -> Vec<Effect> {
        for at in 0..self.members.len() {
            self.give(at);
        }
        let in_state = |state| self.members.iter().any(move |m| m.state() == state);
        if in_state(AgentState::Working) || in_state(AgentState::Blocked) {
            self.done = false;
        } else if self.asked
            && self.answered
            && self.effects.is_empty()
            && !self.members.iter().any(|member| member.resuming)
            && self.pause().is_none()
            && self.queue.is_empty()
            && !self.members.iter().any(Member::fails)
        {
            self.done = true;
            self.asked = false;
            self.answered = false;
        }
        std::mem::take(&mut self.effects)
    }

    fn give(&mut self, at: usize) {
        let member = &self.members[at];
        let name = member.name.clone();
        let for_it = |queued: &GroupQueued| queued.message.to.contains(&name);
        let waits = self.queue.iter().any(for_it) || !member.kept.waiting.is_empty();
        let queued = self.queue.iter().filter(|queued| for_it(queued));
        let from_user = queued
            .map(|queued| queued.message.from.kind == SenderKind::User)
            .chain(member.kept.waiting.iter().map(|w| self.is_from_user(w)))
            .any(|from_user| from_user);
        if self.paused.is_some() || !waits || !member.takes(from_user) {
            return;
        }
        let only_members = !self.queue.iter().any(for_it)
            && (member.kept.waiting.iter()).all(|waiting| self.is_from_member(waiting));
        if only_members {
            if self.wakes >= MAX_WAKES {
                self.paused = Some(GroupPause::Wakes);
                return;
            }
            self.wakes += 1;
        }
        // It is in the group from now on, for all it names.
        for queued in self
            .queue
            .extract_if(.., |queued| for_it(queued))
            .collect::<Vec<_>>()
        {
            let to = queued.message.to.clone();
            let entry = self.put_message(queued.message);
            let at = self.entries.len() - 1;
            self.entries[at].1.at = queued.at.max(self.entries[at.saturating_sub(1)].1.at);
            for name in to {
                if let Some(at) = self.named(&name) {
                    let waiting = Waiting { entry, asks: true };
                    self.members[at].kept.waiting.push(waiting);
                } else if let Some(pane) = self.outside_named(&name) {
                    self.outside.entry(pane).or_default().push(entry);
                }
            }
        }
        let waiting = std::mem::take(&mut self.members[at].kept.waiting);
        self.hand(at, waiting, false);
    }

    /// Gives a Member `messages` as one of its Chat's, with what was said since it was last
    /// given any.
    fn hand(&mut self, at: usize, messages: Vec<Waiting>, steer: bool) {
        let member = &self.members[at];
        let id = MessageId::from_uuid(uuid::Uuid::new_v4());
        let about = (!member.kept.briefed).then(|| {
            let task = self.task.as_ref().filter(|_| member.leader);
            let others = self
                .members
                .iter()
                .map(|m| (m.name.as_str(), m.role.as_str()));
            let about = brief::about(&self.team, &member.name, &member.role, others, task);
            match self.requester.filter(|_| member.leader) {
                Some(_) => about + brief::REQUESTER,
                None => about,
            }
        });
        let own = |waiting: &&Waiting, entry: u64| waiting.entry == entry;
        let (background, left_out) = self.background(member, |entry| {
            (messages.iter().chain(&member.kept.waiting)).any(|waiting| own(&waiting, entry))
        });
        let given: Vec<(String, Vec<MessagePart>)> = (messages.iter())
            .filter_map(|waiting| self.message(waiting.entry))
            .map(|message| (self.called(message), message.parts.clone()))
            .collect();
        let parts = write_wake(&Wake {
            team: &self.team.name,
            member: &member.name,
            about: about.as_deref(),
            background: &background,
            left_out,
            messages: &given,
        });
        let last = self.entries.last().map_or(0, |(_, entry)| entry.id);
        let member = &mut self.members[at];
        member.kept.briefed = true;
        member.kept.seen = last;
        member.after = None;
        // Whoever waits for what came to nothing hears this answer.
        let hands = member.kept.hands.extract_if(.., |hand| hand.cut);
        let mut answers: Vec<Waiting> = hands.flat_map(|hand| hand.messages).collect();
        answers.extend(messages);
        member.kept.hands.push(Hand {
            id,
            messages: answers,
            cut: false,
        });
        let pane = member.pane;
        self.effects.push(Effect::Give {
            pane,
            id,
            parts,
            steer,
        });
    }

    /// What others said that the Member was not told of, oldest first, and how many more there
    /// were: the newest are kept.
    fn background(
        &self,
        member: &Member,
        addressed: impl Fn(u64) -> bool,
    ) -> (Vec<(String, String)>, usize) {
        let unseen = self.entries.iter().rev().map(|(_, entry)| entry);
        let unseen = unseen.take_while(|entry| entry.id > member.kept.seen);
        let mut room = MAX_BACKGROUND_CHARS;
        let (mut said, mut left_out) = (Vec::new(), 0);
        for entry in unseen.filter(|entry| !addressed(entry.id)) {
            let GroupEntryContent::Message(message) = &entry.content else {
                continue;
            };
            let own = message.from.kind == SenderKind::TeamMember
                && message.from.name.as_ref() == Some(&member.name);
            if own {
                continue;
            }
            let text = plain_text(&message.parts);
            let size = text.chars().count();
            if left_out > 0 || size > room && !said.is_empty() {
                left_out += 1;
                continue;
            }
            let text = match text.char_indices().nth(room) {
                Some((end, _)) => format!("{} …", cut_text(&text, end)),
                None => text,
            };
            room = room.saturating_sub(size);
            said.push((self.called(message), text));
        }
        said.reverse();
        (said, left_out)
    }

    /// What a message's author is called in what a Member reads.
    fn called(&self, message: &GroupMessage) -> String {
        match (&message.from.kind, message.pane) {
            (SenderKind::User, _) => USER.into(),
            (SenderKind::TeamMember, _) => message.from.name.clone().unwrap_or_default(),
            (_, pane) => {
                let name = message.from.name.as_deref().unwrap_or("an Agent");
                match pane {
                    Some(pane) => with_pane(name, pane),
                    None => name.to_owned(),
                }
            }
        }
    }

    /// The Agents from outside that something waits for.
    pub(super) fn outside(&self) -> Vec<PaneId> {
        match self.paused {
            Some(_) => Vec::new(),
            None => self.outside.keys().copied().collect(),
        }
    }

    /// What waits for the Agent in `pane`, as its prompt.
    pub(super) fn outside_prompt(&self, pane: PaneId) -> String {
        let waiting = self.outside.get(&pane).into_iter().flatten();
        let messages = waiting.filter_map(|entry| self.message(*entry));
        let lines = messages.map(|message| {
            let text = plain_text(&message.parts);
            format!("[{} · {}] {text}", self.team.name, self.called(message))
        });
        lines.collect::<Vec<_>>().join("\n\n")
    }

    /// Who wrote that, each once.
    pub(super) fn outside_from(&self, pane: PaneId) -> String {
        let waiting = self.outside.get(&pane).into_iter().flatten();
        let mut names: Vec<String> = Vec::new();
        for message in waiting.filter_map(|entry| self.message(*entry)) {
            let name = self.called(message);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names.join(", ")
    }

    /// It has it.
    pub(super) fn outside_told(&mut self, pane: PaneId) {
        self.outside.remove(&pane);
    }
}

fn member_of(member: &GroupMember, kept: MemberRecord) -> Member {
    Member {
        pane: member.pane(),
        name: member.name.clone(),
        role: member.role.clone(),
        leader: member.leader,
        agent: member.chat().agent,
        frozen: kept.hands.iter().any(|hand| !hand.cut),
        kept,
        view: View::default(),
        told: None,
        resuming: false,
        excused: false,
        after: None,
    }
}

/// A message that waits as Clients see it, its text cut: taking it back gives all of it.
fn shown(mut queued: GroupQueued) -> GroupQueued {
    let mut room = SHOWN_QUEUED_TEXT_BYTES;
    for part in &mut queued.message.parts {
        if let MessagePart::Text(text) = part {
            let kept = cut_text(text, room).len();
            text.truncate(kept);
            room -= kept;
        }
    }
    queued
}

fn with_pane(name: &str, pane: PaneId) -> String {
    format!("{name} (Pane {})", pane.as_u64())
}

fn no_member(name: &str) -> Failure {
    Failure::new(kind::MEMBER_NOT_FOUND, format!("the group has no {name}"))
}

#[cfg(test)]
mod tests;
