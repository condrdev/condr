//! Group chats on the wire, `GroupService`'s messages, and what a Server keeps of them (ADR
//! 0120).

use super::chat::{
    caller, decode_answered, decode_category, decode_part, decode_sender, encode_answered,
    encode_category, encode_origin, encode_part, encode_sender, every, message_id,
};
use super::session::{agent_kind, agent_state};
use super::team::{decode_team, encode_team};
use super::*;
use crate::group::{
    GroupActivity, GroupChange, GroupEntry, GroupEntryContent, GroupMemberState, GroupMessage,
    GroupPause, GroupQueued, GroupRecord, GroupReply, GroupRole, GroupState, GroupUpdate, Hand,
    MemberRecord, Waiting,
};
use crate::protocol::calls::{self as domain, CallPayload};
use crate::{GitDiffStat, MAX_TEAM_MEMBERS, MAX_TEAM_ROLES, PaneId, TabId, WorkspaceId};
use prost::Message as _;

fn pane(id: Option<u64>) -> Option<PaneId> {
    id.map(PaneId::from_u64)
}

fn encode_pause(pause: Option<GroupPause>) -> i32 {
    (match pause {
        None => super::GroupPause::Unspecified,
        Some(GroupPause::Wakes) => super::GroupPause::Wakes,
        Some(GroupPause::Restarted) => super::GroupPause::Restarted,
        Some(GroupPause::Stopped) => super::GroupPause::Stopped,
    }) as i32
}

fn decode_pause(pause: i32) -> Option<GroupPause> {
    Some(match super::GroupPause::try_from(pause) {
        Ok(super::GroupPause::Unspecified) => return None,
        Ok(super::GroupPause::Wakes) => GroupPause::Wakes,
        Ok(super::GroupPause::Restarted) => GroupPause::Restarted,
        Ok(super::GroupPause::Stopped) | Err(_) => GroupPause::Stopped,
    })
}

fn encode_message(message: &GroupMessage) -> super::GroupMessage {
    super::GroupMessage {
        id: message.id.as_bytes().to_vec(),
        from: Some(encode_sender(&message.from)),
        pane_id: message.pane.map(PaneId::as_u64),
        parts: message.parts.iter().map(encode_part).collect(),
        to: message.to.clone(),
        reply: message.reply.as_ref().map(|reply| super::GroupReply {
            entry: reply.entry,
            author: Some(encode_sender(&reply.author)),
        }),
        undelivered: message.undelivered.clone(),
        changed: message.changed.map(|changed| super::GroupChange {
            files: changed.files,
            added: changed.stat.added,
            deleted: changed.stat.deleted,
        }),
    }
}

fn decode_message(message: super::GroupMessage) -> WireResult<GroupMessage> {
    Ok(GroupMessage {
        id: message_id(message.id)?,
        from: decode_sender(required(message.from, "author")?)?,
        pane: pane(message.pane_id),
        parts: every(message.parts, "message parts", decode_part)?,
        to: message.to,
        reply: message
            .reply
            .map(|reply| {
                WireResult::Ok(GroupReply {
                    entry: reply.entry,
                    author: decode_sender(required(reply.author, "author")?)?,
                })
            })
            .transpose()?,
        undelivered: message.undelivered,
        changed: message.changed.map(|changed| GroupChange {
            files: changed.files,
            stat: GitDiffStat {
                added: changed.added,
                deleted: changed.deleted,
            },
        }),
    })
}

fn encode_entry(entry: &GroupEntry) -> super::GroupEntry {
    use group_entry::Content;
    super::GroupEntry {
        id: entry.id,
        at: entry.at,
        content: match &entry.content {
            GroupEntryContent::Message(message) => Some(Content::Message(encode_message(message))),
            GroupEntryContent::Joined { member, role } => Some(Content::Joined(GroupJoined {
                member: member.clone(),
                role: role.clone(),
            })),
            GroupEntryContent::Left { member } => Some(Content::Left(member.clone())),
            GroupEntryContent::Answered {
                member,
                request,
                outcome,
                by,
            } => Some(Content::Answered(GroupAnswered {
                member: member.clone(),
                request: request.clone(),
                outcome: encode_answered(*outcome),
                by: Some(encode_sender(by)),
            })),
            GroupEntryContent::Silent { member } => Some(Content::Silent(member.clone())),
            GroupEntryContent::Failed { member, detail } => Some(Content::Failed(GroupFailed {
                member: member.clone(),
                detail: detail.clone(),
            })),
            GroupEntryContent::Stopped { member, by } => Some(Content::Stopped(GroupStopped {
                member: member.clone(),
                by: by.as_ref().map(encode_sender),
            })),
            // Unset, as it arrived.
            GroupEntryContent::Unknown => None,
        },
    }
}

/// One of a kind, or with something in it, that a newer Server added is `Unknown`, never
/// dropped.
fn decode_entry(entry: super::GroupEntry) -> WireResult<GroupEntry> {
    use group_entry::Content;
    let content = || {
        Ok(match member(entry.content)? {
            Content::Message(message) => GroupEntryContent::Message(decode_message(message)?),
            Content::Joined(joined) => GroupEntryContent::Joined {
                member: joined.member,
                role: joined.role,
            },
            Content::Left(member) => GroupEntryContent::Left { member },
            Content::Answered(answered) => GroupEntryContent::Answered {
                member: answered.member,
                request: answered.request,
                outcome: decode_answered(answered.outcome)?,
                by: decode_sender(required(answered.by, "sender")?)?,
            },
            Content::Silent(member) => GroupEntryContent::Silent { member },
            Content::Failed(failed) => GroupEntryContent::Failed {
                member: failed.member,
                detail: failed.detail,
            },
            Content::Stopped(stopped) => GroupEntryContent::Stopped {
                member: stopped.member,
                by: stopped.by.map(decode_sender).transpose()?,
            },
        })
    };
    Ok(GroupEntry {
        id: entry.id,
        at: entry.at,
        content: match content() {
            Ok(content) => content,
            Err(WireError::Unknown) => GroupEntryContent::Unknown,
            Err(error) => return Err(error),
        },
    })
}

fn encode_queued(queued: &GroupQueued) -> super::GroupQueued {
    super::GroupQueued {
        at: queued.at,
        message: Some(encode_message(&queued.message)),
    }
}

fn decode_queued(queued: super::GroupQueued) -> WireResult<GroupQueued> {
    Ok(GroupQueued {
        at: queued.at,
        message: decode_message(required(queued.message, "message")?)?,
    })
}

fn encode_member(member: &GroupMemberState) -> super::GroupMemberState {
    super::GroupMemberState {
        name: member.name.clone(),
        role: member.role.clone(),
        leader: member.leader,
        pane_id: member.pane.as_u64(),
        agent: super::AgentKind::from(member.agent) as i32,
        state: super::AgentState::from(member.state) as i32,
        detail: member.detail.clone(),
        activity: member
            .activity
            .as_ref()
            .map(|activity| super::GroupActivity {
                category: activity.category.map_or(0, encode_category),
                title: activity.title.clone(),
            }),
        since: member.since,
        waiting: member.waiting,
        awaited: member.awaited,
    }
}

fn decode_member(member: super::GroupMemberState) -> WireResult<GroupMemberState> {
    Ok(GroupMemberState {
        name: member.name,
        role: member.role,
        leader: member.leader,
        pane: PaneId::from_u64(member.pane_id),
        agent: agent_kind(member.agent)?,
        state: agent_state(member.state)?,
        detail: member.detail,
        activity: member
            .activity
            .map(|activity| {
                WireResult::Ok(GroupActivity {
                    category: match activity.category {
                        0 => None,
                        category => Some(decode_category(category)?),
                    },
                    title: activity.title,
                })
            })
            .transpose()?,
        since: member.since,
        waiting: member.waiting,
        awaited: member.awaited,
    })
}

fn encode_state(state: &GroupState) -> super::GroupState {
    super::GroupState {
        team: state.team.clone(),
        members: state.members.iter().map(encode_member).collect(),
        roles: state
            .roles
            .iter()
            .map(|role| super::GroupRole {
                name: role.name.clone(),
                agent: super::AgentKind::from(role.agent) as i32,
                description: role.description.clone(),
            })
            .collect(),
        max_members: state.max_members,
        queue: state.queue.iter().map(encode_queued).collect(),
        paused: encode_pause(state.paused),
        requester: state.requester.map(PaneId::as_u64),
    }
}

fn decode_state(state: super::GroupState) -> WireResult<GroupState> {
    bounded(state.members.len(), MAX_TEAM_MEMBERS as usize, "Members")?;
    bounded(state.roles.len(), MAX_TEAM_ROLES, "Roles")?;
    Ok(GroupState {
        team: state.team,
        members: every(state.members, "Members", decode_member)?,
        roles: every(state.roles, "Roles", |role| {
            Ok(GroupRole {
                name: role.name,
                agent: agent_kind(role.agent)?,
                description: role.description,
            })
        })?,
        max_members: state.max_members,
        queue: every(state.queue, "messages", decode_queued)?,
        paused: decode_pause(state.paused),
        requester: pane(state.requester),
    })
}

/// A message the Server's store keeps, or an entry, whole.
pub fn encode_group_entry(entry: &GroupEntry) -> Vec<u8> {
    encode_entry(entry).encode_to_vec()
}

pub fn decode_group_entry(bytes: &[u8]) -> Result<GroupEntry, String> {
    super::GroupEntry::decode(bytes)
        .map_err(|error| error.to_string())
        .and_then(|entry| decode_entry(entry).map_err(|error| error.to_string()))
}

fn encode_waiting(waiting: &[Waiting]) -> Vec<GroupWaiting> {
    (waiting.iter())
        .map(|waiting| GroupWaiting {
            entry: waiting.entry,
            asks: waiting.asks,
        })
        .collect()
}

fn decode_waiting(waiting: Vec<GroupWaiting>) -> Vec<Waiting> {
    (waiting.into_iter())
        .map(|waiting| Waiting {
            entry: waiting.entry,
            asks: waiting.asks,
        })
        .collect()
}

/// What the Server's store keeps of a group chat beside its entries.
pub fn encode_group_record(record: &GroupRecord) -> Vec<u8> {
    super::GroupRecord {
        team: Some(encode_team(&record.team)),
        requester: record.requester.map(PaneId::as_u64),
        members: (record.members.iter())
            .map(|(pane, member)| GroupMemberRecord {
                pane_id: pane.as_u64(),
                seen: member.seen,
                briefed: member.briefed,
                waiting: encode_waiting(&member.waiting),
                hands: (member.hands.iter())
                    .map(|hand| GroupHand {
                        id: hand.id.as_bytes().to_vec(),
                        messages: encode_waiting(&hand.messages),
                        cut: hand.cut,
                    })
                    .collect(),
                failed: member.failed,
                cut: member.cut,
            })
            .collect(),
        numbers: (record.numbers.iter())
            .map(|(role, number)| (role.clone(), *number))
            .collect(),
        queue: record.queue.iter().map(encode_queued).collect(),
        outside: (record.outside.iter())
            .map(|(pane, entries)| GroupOutside {
                pane_id: pane.as_u64(),
                entries: entries.clone(),
            })
            .collect(),
        paused: encode_pause(record.paused),
        wakes: record.wakes,
        asked: record.asked,
        answered: record.answered,
    }
    .encode_to_vec()
}

pub fn decode_group_record(bytes: &[u8]) -> Result<GroupRecord, String> {
    let record = super::GroupRecord::decode(bytes).map_err(|error| error.to_string())?;
    let decode = || -> WireResult<GroupRecord> {
        Ok(GroupRecord {
            team: decode_team(required(record.team, "team")?)?,
            requester: pane(record.requester),
            members: (record.members.into_iter())
                .map(|member| {
                    let hands = every(member.hands, "messages", |hand| {
                        Ok(Hand {
                            id: message_id(hand.id)?,
                            messages: decode_waiting(hand.messages),
                            cut: hand.cut,
                        })
                    })?;
                    let kept = MemberRecord {
                        seen: member.seen,
                        briefed: member.briefed,
                        waiting: decode_waiting(member.waiting),
                        hands,
                        failed: member.failed,
                        cut: member.cut,
                    };
                    Ok((PaneId::from_u64(member.pane_id), kept))
                })
                .collect::<WireResult<_>>()?,
            numbers: record.numbers.into_iter().collect(),
            queue: every(record.queue, "messages", decode_queued)?,
            outside: (record.outside.into_iter())
                .map(|outside| (PaneId::from_u64(outside.pane_id), outside.entries))
                .collect(),
            paused: decode_pause(record.paused),
            wakes: record.wakes,
            asked: record.asked,
            answered: record.answered,
        })
    };
    decode().map_err(|error| error.to_string())
}

// `GroupService`'s messages (ADR 0104).

payload!(domain::GroupTarget => GroupTarget,
    |target| GroupTarget {
        group: target.group.map(PaneId::as_u64),
        caller: target.by.pane.map(PaneId::as_u64),
        origin: encode_origin(target.by.origin),
    },
    |target| Self {
        group: pane(target.group),
        by: caller(target.caller, target.origin)?,
    },
);

fn target(target: Option<GroupTarget>) -> WireResult<domain::GroupTarget> {
    CallPayload::from_wire(required(target, "target")?)
}

payload!(domain::GroupStart => GroupStart,
    |start| GroupStart {
        team: start.team.clone(),
        workspace_id: start.workspace.map(WorkspaceId::as_u64),
        message: start.message.as_ref().map(CallPayload::to_wire).transpose()?,
        caller: start.by.pane.map(PaneId::as_u64),
        origin: encode_origin(start.by.origin),
    },
    |start| Self {
        team: start.team,
        workspace: start.workspace_id.map(WorkspaceId::from_u64),
        message: start.message.map(CallPayload::from_wire).transpose()?,
        by: caller(start.caller, start.origin)?,
    },
);

payload!(domain::GroupStarted => GroupStarted,
    |started| GroupStarted {
        workspace_id: started.workspace.as_u64(),
        tab_id: started.tab.as_u64(),
        group: started.group.as_u64(),
    },
    |started| Self {
        workspace: WorkspaceId::from_u64(started.workspace_id),
        tab: TabId::from_u64(started.tab_id),
        group: PaneId::from_u64(started.group),
    },
);

payload!(domain::GroupSend => GroupSend,
    |send| GroupSend {
        target: Some(send.target.to_wire()?),
        id: send.id.as_bytes().to_vec(),
        parts: send.parts.iter().map(encode_part).collect(),
        to: send.to.clone(),
        reply_to: send.reply_to,
        steer: send.steer,
    },
    |send| Self {
        target: target(send.target)?,
        id: message_id(send.id)?,
        parts: every(send.parts, "message parts", decode_part)?,
        to: send.to,
        reply_to: send.reply_to,
        steer: send.steer,
    },
);

payload!(domain::GroupSent => GroupSent,
    |sent| GroupSent {
        group: sent.group.as_u64(),
        to: sent.to.clone(),
        queued: sent.queued,
    },
    |sent| Self {
        group: PaneId::from_u64(sent.group),
        to: sent.to,
        queued: sent.queued,
    },
);

payload!(domain::GroupMessageRef => GroupMessageRef,
    |message| GroupMessageRef {
        target: Some(message.target.to_wire()?),
        id: message.id.as_bytes().to_vec(),
    },
    |message| Self {
        target: target(message.target)?,
        id: message_id(message.id)?,
    },
);

payload!(domain::GroupMemberAdd => GroupMemberAdd,
    |add| GroupMemberAdd {
        target: Some(add.target.to_wire()?),
        role: add.role.clone(),
    },
    |add| Self {
        target: target(add.target)?,
        role: add.role,
    },
);

payload!(domain::GroupMemberRemove => GroupMemberRemove,
    |remove| GroupMemberRemove {
        target: Some(remove.target.to_wire()?),
        member: remove.member.clone(),
    },
    |remove| Self {
        target: target(remove.target)?,
        member: remove.member,
    },
);

payload!(domain::GroupPageRequest => GroupPageRequest,
    |page| GroupPageRequest {
        target: Some(page.target.to_wire()?),
        before: page.before,
        limit: page.limit,
    },
    |page| Self {
        target: target(page.target)?,
        before: page.before,
        limit: page.limit,
    },
);

payload!(domain::GroupPage => GroupPage,
    |page| GroupPage {
        entries: page.entries.iter().map(encode_entry).collect(),
        earlier: page.earlier,
    },
    |page| Self {
        entries: every(page.entries, "entries", decode_entry)?,
        earlier: page.earlier,
    },
);

payload!(domain::GroupStatus => GroupStatus,
    |status| GroupStatus {
        group: status.group.as_u64(),
        workspace_id: status.workspace.as_u64(),
        state: Some(encode_state(&status.state)),
    },
    |status| Self {
        group: PaneId::from_u64(status.group),
        workspace: WorkspaceId::from_u64(status.workspace_id),
        state: decode_state(required(status.state, "state")?)?,
    },
);

payload!(GroupMemberState => super::GroupMemberState,
    |member| encode_member(member),
    |member| decode_member(member)?,
);

payload!(GroupUpdate => super::GroupUpdate,
    |update| super::GroupUpdate {
        replace: update.replace,
        earlier: update.earlier,
        entries: update.entries.iter().map(encode_entry).collect(),
        state: update.state.as_ref().map(encode_state),
    },
    |update| Self {
        replace: update.replace,
        earlier: update.earlier,
        entries: every(update.entries, "entries", decode_entry)?,
        state: update.state.map(decode_state).transpose()?,
    },
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{MessageId, MessagePart, Origin, RequestOutcome, Sender, ToolCategory};
    use crate::{AgentKind, AgentState, Role, RoleSettings, Team};

    fn lead() -> Sender {
        Sender {
            kind: crate::chat::SenderKind::TeamMember,
            name: Some("lead".into()),
            origin: Origin::Server,
        }
    }

    fn message() -> GroupMessage {
        GroupMessage {
            id: MessageId::from_bytes([7; 16]),
            from: lead(),
            pane: Some(PaneId::from_u64(3)),
            parts: vec![MessagePart::Text("@dev 修这个".into())],
            to: vec!["dev".into()],
            reply: Some(GroupReply {
                entry: 4,
                author: Sender::user(Origin::Phone),
            }),
            undelivered: vec!["dev".into()],
            changed: Some(GroupChange {
                files: 2,
                stat: GitDiffStat {
                    added: 9,
                    deleted: 1,
                },
            }),
        }
    }

    #[test]
    fn every_entry_survives_and_a_newer_one_is_shown_as_unknown() {
        for content in [
            GroupEntryContent::Message(message()),
            GroupEntryContent::Joined {
                member: "dev".into(),
                role: "dev".into(),
            },
            GroupEntryContent::Left {
                member: "dev-2".into(),
            },
            GroupEntryContent::Answered {
                member: "dev".into(),
                request: "rm -rf target".into(),
                outcome: RequestOutcome::Denied,
                by: lead(),
            },
            GroupEntryContent::Silent {
                member: "lead".into(),
            },
            GroupEntryContent::Failed {
                member: "dev".into(),
                detail: "429".into(),
            },
            GroupEntryContent::Stopped {
                member: None,
                by: Some(Sender::user(Origin::Desktop)),
            },
            GroupEntryContent::Unknown,
        ] {
            let entry = GroupEntry {
                id: 9,
                at: 1_700_000_000_000,
                content,
            };
            assert_eq!(
                decode_group_entry(&encode_group_entry(&entry)).unwrap(),
                entry
            );
        }
    }

    #[test]
    fn a_state_survives_and_a_newer_pause_still_pauses() {
        let state = GroupState {
            team: "全栈小队".into(),
            members: vec![GroupMemberState {
                name: "dev".into(),
                role: "dev".into(),
                leader: false,
                pane: PaneId::from_u64(5),
                agent: AgentKind::Codex,
                state: AgentState::Blocked,
                detail: Some("cargo test".into()),
                activity: Some(GroupActivity {
                    category: Some(ToolCategory::Run),
                    title: "cargo test".into(),
                }),
                since: Some(3),
                waiting: 2,
                awaited: true,
            }],
            roles: vec![GroupRole {
                name: "dev".into(),
                agent: AgentKind::Codex,
                description: "writes".into(),
            }],
            max_members: 8,
            queue: vec![GroupQueued {
                at: 8,
                message: message(),
            }],
            paused: Some(GroupPause::Wakes),
            requester: Some(PaneId::from_u64(2)),
        };
        let update = GroupUpdate {
            replace: true,
            earlier: true,
            entries: Vec::new(),
            state: Some(state),
        };
        let mut wire = update.to_wire().unwrap();
        assert_eq!(GroupUpdate::from_wire(wire.clone()).unwrap(), update);
        wire.state.as_mut().unwrap().paused = 99;
        assert_eq!(
            GroupUpdate::from_wire(wire).unwrap().state.unwrap().paused,
            Some(GroupPause::Stopped)
        );
    }

    #[test]
    fn a_record_survives() {
        let record = GroupRecord {
            team: Team {
                id: None,
                name: "x".into(),
                description: String::new(),
                max_members: 2,
                roles: vec![Role {
                    name: "lead".into(),
                    agent: AgentKind::Claude,
                    description: String::new(),
                    prompt: "You lead.".into(),
                    leader: true,
                    settings: RoleSettings::default(),
                }],
            },
            requester: Some(PaneId::from_u64(2)),
            members: [(
                PaneId::from_u64(5),
                MemberRecord {
                    seen: 3,
                    briefed: true,
                    waiting: vec![Waiting {
                        entry: 4,
                        asks: true,
                    }],
                    hands: vec![Hand {
                        id: MessageId::from_bytes([1; 16]),
                        messages: vec![Waiting {
                            entry: 2,
                            asks: false,
                        }],
                        cut: true,
                    }],
                    failed: Some(7),
                    cut: true,
                },
            )]
            .into(),
            numbers: [("lead".to_owned(), 1)].into(),
            queue: vec![GroupQueued {
                at: 1,
                message: message(),
            }],
            outside: [(PaneId::from_u64(2), vec![6])].into(),
            paused: Some(GroupPause::Restarted),
            wakes: 4,
            asked: true,
            answered: false,
        };
        assert_eq!(
            decode_group_record(&encode_group_record(&record)).unwrap(),
            record
        );
    }
}
