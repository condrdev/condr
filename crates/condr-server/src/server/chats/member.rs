//! A Member's Chat as its group chat sees it (ADR 0120): what its Agent does, and what became
//! of the messages the group gave it.

use super::super::groups::{Ended, HandState, View};
use super::super::*;
use super::chat::Chat;
use super::{Chats, images};
use condr_core::chat::{EntryContent, EntryStatus, MarkerKind, MessageId, Turn, TurnId};
use condr_core::chat::{Origin, Sender, SenderKind, TurnOutcome};
use condr_core::group::{GroupActivity, GroupChange};
use condr_core::protocol::Failure;
use condr_core::{AgentState, bound_detail};
use std::collections::BTreeSet;

impl Chat {
    /// `hands` are the messages it is asked about, and `after` the Turn whose next one counts
    /// too, should the Agent begin that by itself.
    pub(super) fn view(&self, hands: &[MessageId], after: Option<&TurnId>) -> View {
        let conversation = &self.talk.conversation;
        let snapshot = self.snapshot();
        let asked = self.talk.requests.first();
        let under_way = self.talk.turn.as_ref();
        let under_way = under_way.and_then(|id| conversation.turn(id));
        let (mut state, mut detail) = (snapshot.state, snapshot.detail);
        // What it was given waits until someone ends the other.
        if let Some(elsewhere) = self.held_elsewhere().filter(|_| self.queued() > 0) {
            (state, detail) = (AgentState::Error, bound_detail(&elsewhere));
        }
        let problem = self.problem().is_some();
        View {
            state,
            detail,
            busy: self.is_busy() || self.is_about_to_work(),
            working: self.is_working(),
            paused: self.is_paused(),
            problem,
            cut: self.was_cut_by_restart(),
            steers: !problem && self.has_turn_ahead() && conversation.offer().abilities.steer,
            loaded: self.is_loaded() || problem,
            asked_at: asked.and_then(|id| conversation.entry(id)?.at),
            activity: under_way.and_then(|turn| self.activity(&turn.id)),
            since: under_way.and_then(|turn| turn.started_at),
            conversation: self.conversations,
            hands: hands.iter().map(|id| (*id, self.hand(*id))).collect(),
            after: after.and_then(|after| {
                let mut turns = conversation.turns().skip_while(|turn| turn.id != *after);
                let next = turns.nth(1)?;
                let own = next.message.is_none() && next.outcome != TurnOutcome::Running;
                own.then(|| self.ended_turn(next))
            }),
            own: conversation.turns().next_back().and_then(|turn| {
                let by = turn.sender.as_ref()?.kind;
                (by == SenderKind::User).then(|| (turn.id.clone(), turn.outcome))
            }),
        }
    }

    /// The latest its Agent is at in the Turn: a tool it runs, or an answer it writes.
    fn activity(&self, turn: &TurnId) -> Option<GroupActivity> {
        let entries = self.talk.conversation.entries().rev();
        entries
            .take_while(|entry| entry.turn.as_ref().is_none_or(|of| of == turn))
            .filter(|entry| entry.status == EntryStatus::Running)
            .find_map(|entry| match &entry.content {
                EntryContent::Tool(tool) => Some(GroupActivity {
                    category: Some(tool.category),
                    title: entry.summary.clone(),
                }),
                EntryContent::Answer { .. } => Some(GroupActivity {
                    category: None,
                    title: String::new(),
                }),
                _ => None,
            })
    }

    fn hand(&self, id: MessageId) -> HandState {
        if self.is_queued(id) {
            return HandState::Waiting;
        }
        match self.turn_of(id) {
            Some(Ok(turn)) if turn.outcome != TurnOutcome::Running => {
                HandState::Ended(self.ended_turn(turn))
            }
            Some(Err(())) => match &self.cleared {
                Some((ids, ended)) if ids.contains(&id) => HandState::Ended(ended.clone()),
                _ => HandState::Gone,
            },
            None if self.awaits_process(id) => HandState::Unknown,
            _ => HandState::UnderWay,
        }
    }

    /// The last Turn, if it is over, and which of `messages` it was for.
    pub(super) fn last_ended<'a>(
        &self,
        messages: impl IntoIterator<Item = &'a MessageId>,
    ) -> Option<(Vec<MessageId>, Ended)> {
        let turn = self.talk.conversation.turns().next_back()?;
        if turn.outcome == TurnOutcome::Running {
            return None;
        }
        let of_it =
            |id: &&MessageId| matches!(self.turn_of(**id), Some(Ok(other)) if other.id == turn.id);
        let messages = messages.into_iter().filter(of_it).copied().collect();
        Some((messages, self.ended_turn(turn)))
    }

    fn ended_turn(&self, turn: &Turn) -> Ended {
        let entries = self.talk.conversation.entries();
        let of_it = entries.filter(|entry| entry.turn.as_ref() == Some(&turn.id));
        let (mut files, mut change) = (BTreeSet::new(), GroupChange::default());
        let mut by: Option<Sender> = None;
        for entry in of_it {
            match &entry.content {
                EntryContent::Tool(tool) => {
                    for diff in &tool.diffs {
                        files.insert(&diff.path);
                        change.stat += diff.stat;
                    }
                }
                EntryContent::Marker(marker) if marker.kind == MarkerKind::Interrupted => {
                    by.clone_from(&marker.by);
                }
                _ => {}
            }
        }
        change.files = files.len() as u32;
        Ended {
            turn: turn.id.clone(),
            outcome: turn.outcome,
            detail: turn.detail.clone(),
            answer: self.talk.answer(&turn.id),
            changed: (!files.is_empty()).then_some(change),
            by,
        }
    }
}

impl Chats {
    /// The Chat in `pane` as its group chat sees it.
    pub(in crate::server) fn view(
        &self,
        pane: PaneId,
        hands: &[MessageId],
        after: Option<&TurnId>,
    ) -> Option<View> {
        Some(self.chat(pane)?.view(hands, after))
    }

    /// The `members` of the group chat in `group` are given messages with its images.
    pub(in crate::server) fn keep_group(
        &mut self,
        group: PaneId,
        members: impl IntoIterator<Item = PaneId>,
    ) {
        let members = members.into_iter().map(|member| (member, group));
        self.groups.extend(members);
    }

    /// It closed, and its images go.
    pub(in crate::server) fn forget_group(
        &mut self,
        group: PaneId,
        members: impl Iterator<Item = PaneId>,
    ) {
        for member in members {
            self.groups.remove(&member);
        }
        self.drop_images(group);
    }

    pub(in crate::server) fn images_of_group(&self, group: PaneId, ids: &[String]) -> Vec<PathBuf> {
        let files = ids
            .iter()
            .filter_map(|id| images::file(&self.images, group, id));
        files.collect()
    }

    /// Where an uploaded image that a message of the Chat in `pane` names is: the group
    /// chat's, for one a Member was given.
    pub(super) fn image_file(&self, pane: PaneId, id: &str) -> Option<PathBuf> {
        let own = images::file(&self.images, pane, id)?;
        match self.groups.get(&pane) {
            Some(group) if !own.exists() => images::file(&self.images, *group, id),
            _ => Some(own),
        }
    }
}

impl RuntimeState {
    /// Continue, for everyone who can press it: gives the message the Agent goes on with.
    pub(in crate::server) fn go_on_in_chat(
        &mut self,
        pane: PaneId,
        origin: Origin,
    ) -> Result<Option<MessageId>, Failure> {
        self.in_chat(pane, |chat| chat.go_on(origin))
    }

    pub(in crate::server) fn interrupt_chat(&mut self, pane: PaneId, by: Sender) {
        self.with_chat(pane, |chat| chat.interrupt(by));
    }

    pub(in crate::server) fn load_chat(&mut self, pane: PaneId) {
        self.with_chat(pane, Chat::load);
    }

    pub(in crate::server) fn take_from_chat(&mut self, pane: PaneId, id: MessageId) {
        let taken = self.with_chat(pane, |chat| chat.take_back(id));
        if let Some(Err(failure)) = taken {
            tracing::warn!(
                "a Member has what the group takes back: {}",
                failure.message
            );
        }
    }
}
