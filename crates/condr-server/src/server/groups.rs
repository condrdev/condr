//! Group chats (ADR 0120): a Team at work in one Workspace. What happens in one is the state
//! machine's, [`group::Group`]; this tells it how its Members' Chats do, does to them what it
//! says, and then keeps the group, shows its Pane's state and tells who watches it.

mod brief;
mod calls;
mod group;
mod watch;

use super::*;
pub(super) use calls::serve;
use condr_core::chat::{MessageId, MessagePart, Origin, RequestOutcome, Sender, SenderKind};
use condr_core::group::{GroupEntry, GroupRecord, GroupState};
use condr_core::protocol::{Caller, ChatSend, Failure, kind};
use condr_core::{GroupContent, Role, RoleSettings, Team};
use group::{Effect, Group, Saying};
pub(super) use group::{Ended, HandState, View};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Groups {
    open: BTreeMap<PaneId, Open>,
    watches: watch::Watches,
    #[cfg(feature = "store")]
    store: Option<Arc<crate::store_writer::StoreWriter>>,
}

struct Open {
    group: Group,
    /// As the store has it, and the [`Group::revision`] up to which it has the entries.
    kept: Option<GroupRecord>,
    kept_entries: u64,
    /// As those who watch it were told of it last.
    told: Option<(u64, GroupState)>,
    /// What happens to its Members is its own doing just now.
    settling: bool,
    /// Something did meanwhile.
    again: bool,
}

impl Open {
    fn new(group: Group) -> Self {
        Self {
            group,
            kept: None,
            kept_entries: 0,
            told: None,
            settling: false,
            again: false,
        }
    }
}

/// What the store has of one group chat.
#[derive(Default)]
pub(crate) struct StoredGroup {
    pub(crate) record: Option<GroupRecord>,
    pub(crate) entries: Vec<GroupEntry>,
}

fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn new_id() -> MessageId {
    MessageId::from_uuid(uuid::Uuid::new_v4())
}

impl Groups {
    pub(super) fn contains(&self, pane: PaneId) -> bool {
        self.open.contains_key(&pane)
    }

    /// The group chat a Member's Pane is in.
    pub(super) fn of(&self, member: PaneId) -> Option<PaneId> {
        let mut open = self.open.iter();
        let found = open.find(|(_, open)| open.group.panes().any(|pane| pane == member));
        found.map(|(group, _)| *group)
    }

    /// The other Members' Panes of the group chat that `member` is in.
    pub(super) fn beside(&self, member: PaneId) -> Vec<PaneId> {
        let group = self.of(member).map(|group| &self.open[&group].group);
        let members = group.into_iter().flat_map(Group::panes);
        members.filter(|pane| *pane != member).collect()
    }

    pub(super) fn needed_images(&self) -> Vec<(PaneId, String)> {
        let images = self.open.iter().flat_map(|(pane, open)| {
            let images = open.group.images();
            images.map(|image| (*pane, image.to_owned()))
        });
        images.collect()
    }
}

impl RuntimeState {
    /// Something happened to the group chat in `group`, or to one of its Members: everything
    /// that follows from it.
    fn group_changed(&mut self, group: PaneId) {
        let Some(open) = self.groups.open.get_mut(&group) else {
            return;
        };
        open.again = true;
        if open.settling {
            return;
        }
        open.settling = true;
        while !self.chats.is_stopping()
            && let Some(open) = self.groups.open.get_mut(&group)
            && std::mem::take(&mut open.again)
        {
            self.look_at_members(group);
            let Some(open) = self.groups.open.get_mut(&group) else {
                return;
            };
            open.group.now = unix_millis();
            let effects = open.group.settle();
            open.again |= !effects.is_empty();
            for effect in effects {
                self.carry_out(group, effect);
            }
            self.tell_outside(group);
        }
        let Some(open) = self.groups.open.get_mut(&group) else {
            return;
        };
        open.settling = false;
        let snapshot = open.group.snapshot();
        self.keep_group(group, None);
        apply_agent_refresh(self, group, Some(snapshot));
        self.notify_group_watches(group);
    }

    fn look_at_members(&mut self, group: PaneId) {
        let task = (self.session.workspace_for_pane(group))
            .and_then(|workspace| self.tasks.as_ref()?.named(workspace.id()));
        let Some(open) = self.groups.open.get_mut(&group) else {
            return;
        };
        open.group.now = unix_millis();
        open.group.task = task;
        for member in open.group.panes().collect::<Vec<_>>() {
            let (hands, after) = open.group.asks(member);
            if let Some(view) = self.chats.view(member, &hands, after.as_ref()) {
                open.group.look(member, view);
            }
        }
    }

    fn carry_out(&mut self, group: PaneId, effect: Effect) {
        match effect {
            Effect::Give {
                pane,
                id,
                parts,
                steer,
            } => {
                let sender = Sender {
                    kind: SenderKind::Condr,
                    name: None,
                    origin: Origin::Server,
                };
                let message = ChatSend {
                    steer,
                    ..ChatSend::new(pane, id, parts, Caller::app(Origin::Server))
                };
                if let Err(failure) = self.send_to_chat(message, sender, None)
                    && let Some(open) = self.groups.open.get_mut(&group)
                {
                    open.group.refused(pane, id, failure.message);
                }
            }
            Effect::TakeBack { pane, id } => self.take_from_chat(pane, id),
            Effect::Interrupt { pane, by } => self.interrupt_chat(pane, by),
            Effect::Load { pane } => self.load_chat(pane),
            Effect::GoOn { pane } => {
                let went_on = self.go_on_in_chat(pane, Origin::Server);
                let stuck = self.chats.is_stuck(pane);
                let Some(open) = self.groups.open.get_mut(&group) else {
                    return;
                };
                match went_on {
                    Ok(id) => open.group.went_on(pane, id),
                    // What it was given is done, or waits in its queue.
                    Err(failure) if failure.is(kind::NOTHING_TO_CONTINUE) && !stuck => {
                        open.group.went_on(pane, None);
                    }
                    Err(failure) => open.group.cannot_go_on(pane, failure.message),
                }
            }
        }
    }

    /// Gives the Agents from outside what waits for them, once each is at its prompt.
    fn tell_outside(&mut self, group: PaneId) {
        let Some(open) = self.groups.open.get(&group) else {
            return;
        };
        for pane in open.group.outside() {
            let Some(open) = self.groups.open.get(&group) else {
                return;
            };
            let prompt = open.group.outside_prompt(pane);
            let from = open.group.outside_from(pane);
            if self.tell_agent(group, pane, prompt, from)
                && let Some(open) = self.groups.open.get_mut(&group)
            {
                open.group.outside_told(pane);
            }
        }
    }

    /// Says whether the Agent in `pane` has it: as a message in its own group chat, in its
    /// Chat, or typed into its terminal.
    fn tell_agent(&mut self, group: PaneId, pane: PaneId, prompt: String, from: String) -> bool {
        if let Some(home) = self.groups.of(pane) {
            let team = self.groups.open[&group].group.team().to_owned();
            let Some(open) = self.groups.open.get_mut(&home) else {
                return true;
            };
            let Some(member) = open.group.member(pane) else {
                return true;
            };
            open.group.now = unix_millis();
            let said = open.group.say(Saying {
                id: new_id(),
                from: Sender {
                    kind: SenderKind::Agent,
                    name: Some(team),
                    origin: Origin::Server,
                },
                pane: None,
                parts: vec![MessagePart::Text(prompt)],
                to: vec![member.name],
                reply_to: None,
                steer: false,
                forwarded: true,
            });
            self.group_changed(home);
            return said.is_ok();
        }
        let Some(info) = self.agent_info(pane) else {
            return false;
        };
        let rests = !info.launch_pending && info.agent.state.at_prompt();
        if !rests || self.chats.is_paused(pane) {
            return false;
        }
        if info.chat.is_some() {
            let sender = Sender {
                kind: SenderKind::TeamMember,
                name: Some(from),
                origin: Origin::Server,
            };
            return self.send_from_server(pane, prompt, sender).is_ok();
        }
        let terminal = self.terminals.get(pane);
        let terminal = terminal.filter(|it| it.running_agent() == Some(info.agent.kind));
        terminal.is_some_and(|terminal| {
            let typed = |ch: &char| !ch.is_control() || matches!(ch, '\n' | '\t');
            terminal
                .submit(&prompt.chars().filter(typed).collect::<String>())
                .is_ok()
        })
    }

    /// The Chat in `pane` has changed, or the Agent in a terminal.
    pub(super) fn group_agent_changed(&mut self, pane: PaneId) {
        if let Some(group) = self.groups.of(pane) {
            self.group_changed(group);
        }
        for group in self.groups_with(|group| group.outside().contains(&pane)) {
            self.group_changed(group);
        }
    }

    fn groups_with(&self, which: impl Fn(&Group) -> bool) -> Vec<PaneId> {
        let open = self.groups.open.iter();
        let open = open.filter(|(_, open)| which(&open.group));
        open.map(|(pane, _)| *pane).collect()
    }

    /// `by` is about to do something to the Chat in `pane`. Where that is the person and it is a
    /// Member's, they know by then who failed in its group.
    pub(super) fn person_acts_on(&mut self, pane: PaneId, by: &Sender) {
        if by.kind == SenderKind::User
            && let Some(group) = self.groups.of(pane)
            && let Some(open) = self.groups.open.get_mut(&group)
        {
            open.group.person_acts_on(pane);
        }
    }

    /// Someone had the Member in `pane` go on, in its own Chat or from the group: `id` is the
    /// message that did.
    pub(super) fn group_member_went_on(&mut self, pane: PaneId, id: Option<MessageId>) {
        if let Some(group) = self.groups.of(pane)
            && let Some(open) = self.groups.open.get_mut(&group)
        {
            open.group.went_on(pane, id);
            self.group_changed(group);
        }
    }

    /// Someone answered a Request of the Chat in `pane`, which `request` says in a line.
    pub(super) fn group_request_answered(
        &mut self,
        pane: PaneId,
        request: String,
        outcome: RequestOutcome,
        by: Sender,
    ) {
        if let Some(group) = self.groups.of(pane)
            && let Some(open) = self.groups.open.get_mut(&group)
        {
            open.group.now = unix_millis();
            open.group.request_answered(pane, request, outcome, by);
            self.group_changed(group);
        }
    }

    /// The Pane closed: the group chat in it ends with all that was said, and what an Agent
    /// in it was to hear goes.
    pub(super) fn group_pane_closed(&mut self, pane: PaneId) {
        if let Some(open) = self.groups.open.remove(&pane) {
            self.groups.watches.pane_closed(pane);
            self.chats.forget_group(pane, open.group.panes());
            self.forget_group(pane);
        }
        for group in self.groups_with(|group| group.knows(pane)) {
            if let Some(open) = self.groups.open.get_mut(&group) {
                open.group.left(pane);
            }
            self.group_changed(group);
        }
    }

    /// Who wrote or did it, and the Pane of an Agent from outside, as the group chat in
    /// `group` has it: a Member of another is called with its Team's name.
    fn group_sender(&self, group: PaneId, by: Caller) -> (Sender, Option<PaneId>) {
        let mut sender = self.chat_sender(by);
        let member = by.pane.and_then(|pane| self.groups.of(pane));
        if let Some(other) = member.filter(|other| *other != group) {
            let team = self.groups.open[&other].group.team();
            let name = sender.name.as_deref().unwrap_or_default();
            sender.name = Some(format!("{name} ({team})"));
            sender.kind = SenderKind::Agent;
        }
        let outside = by.pane.filter(|_| sender.kind == SenderKind::Agent);
        (sender, outside)
    }

    /// The name of the Member whose Chat is in `pane`.
    pub(super) fn group_member_name(&self, pane: PaneId) -> Option<String> {
        let group = self.groups.of(pane)?;
        Some(self.groups.open[&group].group.member(pane)?.name)
    }

    /// Refuses what only a Pane of the layout can do.
    pub(super) fn is_no_member(&self, pane: PaneId) -> Result<(), Failure> {
        match self.group_member_name(pane) {
            None => Ok(()),
            Some(name) => Err(Failure::new(
                kind::NOT_ALLOWED,
                format!("{name} is a Member of a group chat, whose Agent and Chat stay"),
            )),
        }
    }

    /// Takes the group chats of the Session just restored, with what the store kept of each.
    pub(super) fn restore_groups(
        &mut self,
        mut stored: BTreeMap<PaneId, StoredGroup>,
        #[cfg(feature = "store")] store: Option<Arc<crate::store_writer::StoreWriter>>,
    ) {
        #[cfg(feature = "store")]
        {
            self.groups.store = store;
        }
        let panes = self.session.workspaces().iter().flat_map(|w| w.tabs());
        let groups: Vec<(PaneId, GroupContent)> = panes
            .flat_map(|tab| tab.panes())
            .filter_map(|pane| Some((pane.id(), pane.group()?.clone())))
            .collect();
        for (pane, content) in groups {
            let StoredGroup { record, entries } = stored.remove(&pane).unwrap_or_default();
            let now = unix_millis();
            let group = match &record {
                Some(record) => Group::restore(record.clone(), entries, &content.members, now),
                None => Group::open(self.team_of(&content), None, &content.members, now),
            };
            let members: Vec<PaneId> = group.panes().collect();
            self.chats.keep_group(pane, members);
            let open = Open {
                kept: record,
                ..Open::new(group)
            };
            self.groups.open.insert(pane, open);
            self.group_changed(pane);
        }
        for pane in stored.into_keys() {
            self.forget_group(pane);
        }
    }

    /// The Team of a group chat the store has lost: the one of that name, else what the
    /// Session says of it.
    fn team_of(&self, content: &GroupContent) -> Team {
        if let Ok(team) = self.get_team(&content.team) {
            return team;
        }
        let mut roles: Vec<Role> = Vec::new();
        for member in &content.members {
            if roles.iter().all(|role| role.name != member.role) {
                roles.push(Role {
                    name: member.role.clone(),
                    agent: member.chat().agent,
                    description: String::new(),
                    prompt: String::new(),
                    leader: member.leader,
                    settings: RoleSettings::default(),
                });
            }
        }
        Team {
            id: None,
            name: content.team.clone(),
            description: String::new(),
            max_members: condr_core::DEFAULT_TEAM_MEMBERS,
            roles,
        }
    }

    /// Writes what the store does not have yet, and tells `written` once it is there, or that
    /// it is as kept as it will be.
    fn keep_group(&mut self, pane: PaneId, written: Option<Box<dyn FnOnce() + Send>>) {
        #[cfg(feature = "store")]
        if let Some(store) = &self.groups.store
            && let Some(open) = self.groups.open.get_mut(&pane)
        {
            let record = open.group.record();
            let entries = open.group.changes(open.kept_entries);
            let entries: Vec<GroupEntry> = entries.map(|(_, entry)| entry.clone()).collect();
            let changed = open.kept.as_ref() != Some(&record);
            open.kept_entries = open.group.revision();
            if changed {
                open.kept = Some(record.clone());
            }
            let record = changed.then_some(record);
            let written = written.map(|tell| -> chats::stored::Written { Box::new(|_| tell()) });
            store.keep_group(pane, record, entries, written);
            return;
        }
        #[cfg(not(feature = "store"))]
        let _ = pane;
        if let Some(written) = written {
            written();
        }
    }

    fn forget_group(&self, pane: PaneId) {
        #[cfg(feature = "store")]
        if let Some(store) = &self.groups.store {
            store.forget_group(pane);
        }
        #[cfg(not(feature = "store"))]
        let _ = pane;
    }
}
