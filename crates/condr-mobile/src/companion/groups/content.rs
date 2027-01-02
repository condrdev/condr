//! What an open group chat has of its conversation, and what of that the app has not taken
//! yet (ADR 0120).

use super::views::*;
use super::*;
use crate::companion::chats::markdown;
use crate::companion::chats::views::{parts, sender};
use crate::companion::rooms::{Feed, Followed, Received};
use crate::{ChatEnded, ChatPart};
use condr_client::chat;
use condr_client::group::GroupModel;
use condr_core::chat::{MessagePart, SenderKind};
use condr_core::group::{
    GroupEntry, GroupEntryContent, GroupMessage, GroupReply, GroupUpdate, mentions,
};
use condr_core::protocol::Failure;

#[derive(Default)]
pub(in crate::companion) struct Content {
    pub(super) model: GroupModel,
    feed: Feed,
    /// The entries the app has not taken as they are.
    changed: HashSet<u64>,
    told: Told,
    /// What the app answers last, which may be older than all that is here by now.
    pub(super) replying: Option<GroupReply>,
}

/// What the app took last.
#[derive(Default)]
struct Told {
    order: Vec<u64>,
    /// The failure of each Member that could go on from it.
    retries: HashSet<u64>,
    now: Option<GroupNow>,
}

impl Followed for Content {
    type Update = GroupUpdate;

    fn rooms(device: &mut Device) -> &mut Vec<Arc<Room<Self>>> {
        &mut device.groups
    }

    fn is_offered(device: &Device) -> bool {
        device.takes_groups
    }

    fn watch(&self, pane: PaneId) -> Request {
        GroupRequest::WatchGroup(GroupTarget::of(pane, BY)).into()
    }

    fn change(address: String, pane: u64) -> Change {
        Change::Group { address, pane }
    }

    fn feed(&mut self) -> &mut Feed {
        &mut self.feed
    }

    fn caught_up(&self) -> bool {
        self.model.caught_up()
    }

    fn disconnected(&mut self) {
        self.model.disconnected();
    }

    fn receive(&mut self, outcome: Result<GroupUpdate, Failure>) -> Received {
        let who = |model: &GroupModel| -> Vec<_> {
            let members = model.members().iter();
            members.map(|m| (m.name.clone(), m.pane, m.agent)).collect()
        };
        let before = who(&self.model);
        let changes = match self.model.receive(outcome) {
            chat::Received::Applied(changes) => changes,
            chat::Received::Reopen => return Received::Reopen,
            chat::Received::Ended(reason) => {
                self.end(ChatEnded::Failed(reason));
                return Received::Ended;
            }
        };
        self.feed.ended = None;
        self.changed.extend(changes.entries);
        // What an entry names, and under which mark, is as the Members are now.
        if before != who(&self.model) {
            let entries = self.model.entries().iter();
            self.changed.extend(entries.map(|entry| entry.id));
        }
        Received::Applied
    }
}

impl Content {
    /// Adds the entries `request` asked for, unless others came meanwhile.
    pub(super) fn take_page(&mut self, request: &GroupPageRequest, page: GroupPage) -> bool {
        let ids: Vec<u64> = page.entries.iter().map(|entry| entry.id).collect();
        let taken = self.model.take_page(request, page);
        if taken {
            self.changed.extend(ids);
        }
        taken
    }

    pub(super) fn take(&mut self) -> GroupChanges {
        let mut taken = GroupChanges::default();
        let changed = std::mem::take(&mut self.changed);
        let entries = self.model.entries();
        let order: Vec<u64> = entries.iter().map(|entry| entry.id).collect();
        let retries = order.iter().copied();
        let retries: HashSet<u64> = retries
            .filter(|id| self.model.retries(*id).is_some())
            .collect();
        for entry in entries {
            let retried = self.told.retries.contains(&entry.id) != retries.contains(&entry.id);
            if retried || changed.contains(&entry.id) {
                taken.rows.push(GroupRow {
                    id: entry.id,
                    at: entry.at,
                    content: self.row(entry, retries.contains(&entry.id)),
                });
            }
        }
        self.told.retries = retries;
        if self.told.order != order {
            taken.order = Some(order.clone());
            self.told.order = order;
        }
        let now = self.now();
        if self.told.now != now {
            taken.now.clone_from(&now);
            self.told.now = now;
        }
        taken
    }

    pub(super) fn reply(&mut self, entry: u64) -> Option<GroupReply> {
        if let Some(reply) = self.model.reply(entry) {
            self.replying = Some(reply);
        }
        self.replying.clone().filter(|reply| reply.entry == entry)
    }

    pub(super) fn replied(&self, reply: &GroupReply) -> GroupReplied {
        let message = self.model.message(reply.entry);
        GroupReplied {
            row: reply.entry,
            by: (&reply.author).into(),
            parts: message.map_or_else(Vec::new, |message| parts(&message.parts)),
        }
    }

    /// What a message that waits answers, and whom it is for.
    pub(super) fn queued(&self, id: MessageId) -> (Option<GroupReply>, Vec<String>) {
        let mut queue = self
            .model
            .state()
            .into_iter()
            .flat_map(|state| &state.queue);
        let queued = queue.find(|queued| queued.message.id == id);
        let said = queued.map(|queued| (queued.message.reply.clone(), queued.message.to.clone()));
        said.unwrap_or_default()
    }

    /// None before anything came.
    fn now(&self) -> Option<GroupNow> {
        let ended = self.feed.ended.clone();
        let state = self.model.state();
        if state.is_none() && ended.is_none() {
            return None;
        }
        Some(GroupNow {
            updating: ended.is_none() && !self.model.caught_up(),
            ended,
            earlier: self.model.has_earlier(),
            ..state.map(Into::into).unwrap_or_default()
        })
    }

    fn row(&self, entry: &GroupEntry, retries: bool) -> GroupRowContent {
        match &entry.content {
            GroupEntryContent::Message(message) => self.message(message),
            GroupEntryContent::Joined { member, .. } => GroupRowContent::Joined {
                member: member.clone(),
            },
            GroupEntryContent::Left { member } => GroupRowContent::Left {
                member: member.clone(),
            },
            GroupEntryContent::Answered {
                member,
                request,
                outcome,
                by,
            } => GroupRowContent::Answered {
                member: member.clone(),
                request: request.clone(),
                outcome: (*outcome).into(),
                by: by.into(),
            },
            GroupEntryContent::Silent { member } => GroupRowContent::Silent {
                member: member.clone(),
            },
            GroupEntryContent::Failed { member, detail } => GroupRowContent::Failed {
                by: self.speaker(Some(member), None),
                detail: detail.clone(),
                retries,
            },
            GroupEntryContent::Stopped { member, by } => GroupRowContent::Stopped {
                member: member.clone(),
                by: by.as_ref().map(Into::into),
            },
            GroupEntryContent::Unknown => GroupRowContent::Unknown,
        }
    }

    fn message(&self, message: &GroupMessage) -> GroupRowContent {
        let reply = message.reply.as_ref().map(|reply| &reply.author);
        let undelivered = message.undelivered.clone();
        if message.from.kind == SenderKind::User {
            return GroupRowContent::Mine {
                sender: sender(Some(&message.from)),
                parts: self.named(&message.parts),
                reply: reply.map(Into::into),
                undelivered,
            };
        }
        let text = self.model.link_names(&plain_text(&message.parts));
        GroupRowContent::Said {
            by: self.speaker(message.from.name.as_deref(), message.pane),
            blocks: markdown::blocks(&text),
            reply: reply
                .filter(|author| author.kind != SenderKind::User)
                .map(Into::into),
            undelivered,
            changed: message.changed.map(|changed| GroupChanged {
                files: changed.files,
                added: changed.stat.added,
                deleted: changed.stat.deleted,
            }),
        }
    }

    fn speaker(&self, name: Option<&str>, pane: Option<PaneId>) -> GroupSpeaker {
        let member = name.and_then(|name| self.model.member(name));
        let member = member.filter(|_| pane.is_none());
        GroupSpeaker {
            name: name.map(str::to_owned),
            kind: member.map(|member| member.agent.spec().id.to_owned()),
            member: member.map(|member| member.pane.as_u64()),
            pane: pane.map(PaneId::as_u64),
        }
    }

    /// `parts` with each Member they name as a part of its own.
    fn named(&self, parts: &[MessagePart]) -> Vec<ChatPart> {
        let names = self.model.members().iter().map(|member| &*member.name);
        let mut shown = Vec::new();
        let text = |text: &str| ChatPart::Text { text: text.into() };
        for part in parts {
            let MessagePart::Text(said) = part else {
                shown.push(part.into());
                continue;
            };
            let mut at = 0;
            for mention in mentions(said, names.clone()) {
                if at < mention.range.start {
                    shown.push(text(&said[at..mention.range.start]));
                }
                at = mention.range.end;
                shown.push(ChatPart::Mention {
                    text: said[mention.range].to_owned(),
                });
            }
            if at < said.len() {
                shown.push(text(&said[at..]));
            }
        }
        shown
    }
}
