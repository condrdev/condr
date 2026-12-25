//! The Device's Teams and their runs (ADR 0082), kept in the Server's state under its lock
//! and written to the store off it. A Team run's Members are its own records, Member name
//! to Pane; no Pane carries them. Messages wait in each recipient's queue and are typed in
//! when its Agent is at its prompt; the Team log goes only to connections watching it.

use super::*;
use condr_core::chat::{Origin, Sender, SenderKind};
use condr_core::protocol::{
    Failure, Respond, TeamCall, TeamLog, TeamRunRequest, TeamRunResponse, TeamSent, TeamStart,
    Watch, WorkspaceQuery, kind,
};
use condr_core::{
    AgentState, Delivery, DeliveryState, MAX_TEAM_MESSAGE_BYTES, MemberRecord, MemberStatus,
    RunAction, RunTarget, TabId, Team, TeamId, TeamLogEntry, TeamLogEvent, TeamLogUpdate,
    TeamMessage, TeamRunId, TeamRunRecord, TeamRunStatus,
};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Starting a Team run's Leader and bringing in its Members, off the lock.
pub(super) mod start;

/// A message longer than this is written to a file, and its line in the prompt gives the
/// path instead (ADR 0082).
const INLINE_MESSAGE_BYTES: usize = 4 * 1024;
/// The sender of a request from outside any Pane: the person (ADR 0082).
const USER: &str = "user";

/// One connection's watch of a Workspace's Team log (ADR 0104).
pub(super) struct TeamLogWatch {
    workspace: WorkspaceId,
    stream: Watch<TeamLogUpdate>,
}

pub(super) struct Teams {
    items: BTreeMap<TeamId, Team>,
    runs: BTreeMap<TeamRunId, TeamRunRecord>,
    #[cfg(feature = "store")]
    store: Option<Arc<crate::store_writer::StoreWriter>>,
    /// Where each run's Briefs and long messages go: `<data directory>/team-runs/<run>`.
    files: PathBuf,
    /// The Workspaces whose run is starting, which no second Start may take.
    starting: HashSet<WorkspaceId>,
    /// The Members being brought in, per run, which count against `max_members`.
    adding: HashMap<TeamRunId, u32>,
}

fn error(code: &str, message: impl Into<String>) -> Failure {
    Failure::new(code, message)
}

fn stopping() -> Failure {
    error(kind::SERVER_STOPPING, "the Server is stopping")
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// Who a message waits for.
#[derive(Clone, Debug, Eq, PartialEq)]
enum Recipient {
    Member(String),
    Requester,
}

impl Recipient {
    fn name(&self) -> &str {
        match self {
            Self::Member(name) => name,
            Self::Requester => "requester",
        }
    }
}

impl Teams {
    /// Teams kept in memory only, their runs' files under `files`.
    pub(super) fn in_memory(files: PathBuf) -> Self {
        Self {
            items: BTreeMap::new(),
            runs: BTreeMap::new(),
            #[cfg(feature = "store")]
            store: None,
            files,
            starting: HashSet::new(),
            adding: HashMap::new(),
        }
    }

    /// The Device's Teams and runs as the Server's database keeps them.
    pub(super) fn open(stored: &mut super::stored::Stored, files: PathBuf) -> Self {
        let mut teams = Self::in_memory(files);
        teams.items = std::mem::take(&mut stored.teams)
            .into_iter()
            .filter_map(|team| Some((team.id?, team)))
            .collect();
        teams.runs = std::mem::take(&mut stored.runs)
            .into_iter()
            .map(|run| (run.id, run))
            .collect();
        #[cfg(feature = "store")]
        {
            teams.store = stored.store.clone();
        }
        teams
    }

    /// Puts a run in place as if it had started, for tests that need no shells.
    #[cfg(test)]
    pub(super) fn insert_run(&mut self, record: TeamRunRecord) {
        self.runs.insert(record.id, record);
    }

    #[cfg(test)]
    pub(super) fn run(&self, id: TeamRunId) -> Option<&TeamRunRecord> {
        self.runs.get(&id)
    }

    fn persist_team(&self, id: TeamId) {
        #[cfg(feature = "store")]
        if let Some(store) = &self.store {
            store.schedule_team(id, self.items.get(&id).cloned());
        }
        #[cfg(not(feature = "store"))]
        let _ = id;
    }

    fn persist_run(&self, id: TeamRunId) {
        #[cfg(feature = "store")]
        if let Some(store) = &self.store {
            store.schedule_team_run(id, self.runs.get(&id).cloned());
        }
        #[cfg(not(feature = "store"))]
        let _ = id;
    }

    fn by_name(&self, name: &str) -> Option<&Team> {
        self.items.values().find(|team| team.name == name)
    }

    pub(super) fn run_directory(&self, id: TeamRunId) -> PathBuf {
        self.files.join(id.to_string())
    }

    /// The run going in `workspace`.
    fn going(&self, workspace: WorkspaceId) -> Option<TeamRunId> {
        self.runs
            .values()
            .find(|run| run.workspace == workspace && !run.ended)
            .map(|run| run.id)
    }

    /// The run going in `workspace`, else its last one; ids are ordered by when they began.
    fn latest(&self, workspace: WorkspaceId) -> Option<TeamRunId> {
        self.going(workspace).or_else(|| {
            self.runs
                .values()
                .filter(|run| run.workspace == workspace)
                .map(|run| run.id)
                .max()
        })
    }

    /// The run going that `pane` is a Member of.
    fn member_run(&self, pane: PaneId) -> Option<TeamRunId> {
        self.runs
            .values()
            .find(|run| !run.ended && run.members.iter().any(|member| member.pane == pane))
            .map(|run| run.id)
    }

    /// Removes a run with its files.
    fn forget(&mut self, id: TeamRunId) {
        if self.runs.remove(&id).is_some() {
            self.persist_run(id);
            let directory = self.run_directory(id);
            if let Err(error) = std::fs::remove_dir_all(&directory)
                && error.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!("cannot remove {}: {error}", directory.display());
            }
        }
    }
}

fn leader_of(run: &TeamRunRecord) -> Option<&MemberRecord> {
    let role = run.team.leader()?;
    run.members.iter().find(|member| member.role == role.name)
}

fn next_entry(run: &TeamRunRecord) -> u64 {
    run.log.last().map_or(1, |entry| entry.id + 1)
}

/// The first `INLINE_MESSAGE_BYTES` of `text`, cut on a character boundary.
fn inline_prefix(text: &str) -> &str {
    let mut end = INLINE_MESSAGE_BYTES.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A message is plain text an Agent's prompt can take, as `agent prompt` checks it.
fn check_message(text: &str) -> Result<(), Failure> {
    if text.trim().is_empty()
        || text.len() > MAX_TEAM_MESSAGE_BYTES
        || text
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t'))
    {
        return Err(error(
            kind::INVALID_MESSAGE,
            "a message is 1 byte to 1 MiB of text without terminal control characters",
        ));
    }
    Ok(())
}

impl RuntimeState {
    /// The name `pane` has as a Member of a run going on.
    pub(super) fn team_member_name(&self, pane: PaneId) -> Option<String> {
        let teams = self.teams.as_ref()?;
        let members = &teams.runs.get(&teams.member_run(pane)?)?.members;
        let member = members.iter().find(|member| member.pane == pane)?;
        Some(member.name.clone())
    }

    fn teams(&self) -> Result<&Teams, Failure> {
        self.teams
            .as_ref()
            .ok_or_else(|| error(kind::INTERNAL_ERROR, "this Server was built without Teams"))
    }

    fn teams_mut(&mut self) -> Result<&mut Teams, Failure> {
        self.teams
            .as_mut()
            .ok_or_else(|| error(kind::INTERNAL_ERROR, "this Server was built without Teams"))
    }

    // The Team requests answered under the lock: every one but `StartTeam` and an
    // `AddMember`, which go to `start`.

    /// Every Team, without its Roles' prompts, by name.
    pub(super) fn list_teams(&self) -> Result<Vec<Team>, Failure> {
        let mut teams = self
            .teams()?
            .items
            .values()
            .map(Team::summary)
            .collect::<Vec<_>>();
        teams.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(teams)
    }

    pub(super) fn get_team(&self, name: &str) -> Result<Team, Failure> {
        self.teams()?
            .by_name(name)
            .cloned()
            .ok_or_else(|| not_found(name))
    }

    pub(super) fn delete_team(&mut self, name: &str) -> Result<(), Failure> {
        let teams = self.teams_mut()?;
        let id = teams
            .by_name(name)
            .and_then(|team| team.id)
            .ok_or_else(|| not_found(name))?;
        teams.items.remove(&id);
        teams.persist_team(id);
        Ok(())
    }

    /// One action on a run, but `AddMember`. The Panes it closes come back in `closing`,
    /// to close off the lock as any layout change closes them.
    pub(super) fn act_on_team_run(
        &mut self,
        request: TeamRunRequest,
        closing: &mut Vec<PaneId>,
    ) -> Result<TeamRunResponse, Failure> {
        let TeamRunRequest {
            target,
            caller,
            action,
        } = request;
        let run = self.resolve_run(target, caller)?;
        match action {
            RunAction::Status => Ok(TeamRunResponse::Run(self.run_status(run))),
            RunAction::Log => Ok(TeamRunResponse::Log(TeamLog {
                run,
                entries: self.teams()?.runs[&run].log.clone(),
            })),
            RunAction::Send { to, message } => self.team_send(run, caller, &to, message),
            RunAction::RemoveMember { member } => {
                self.team_remove_member(run, caller, &member, closing)
            }
            RunAction::Stop { close_members } => {
                self.team_stop(run, caller, close_members, closing)
            }
            RunAction::AddMember { .. } => unreachable!("a Member starts off the lock"),
        }
    }

    pub(super) fn set_team(&mut self, mut team: Team) -> Result<Team, Failure> {
        team.validate()
            .map_err(|message| error(kind::INVALID_TEAM, message))?;
        let teams = self.teams_mut()?;
        if let Some(id) = team.id
            && !teams.items.contains_key(&id)
        {
            return Err(error(
                kind::TEAM_NOT_FOUND,
                format!("no Team has the id {id}"),
            ));
        }
        if teams
            .items
            .values()
            .any(|other| other.name == team.name && other.id != team.id)
        {
            return Err(error(
                kind::NAME_TAKEN,
                format!("another Team is named {}", team.name),
            ));
        }
        let id = *team
            .id
            .get_or_insert_with(|| TeamId::from_uuid(uuid::Uuid::now_v7()));
        teams.items.insert(id, team.clone());
        teams.persist_team(id);
        Ok(team)
    }

    /// Which run a command means (ADR 0082): the one named, else the Workspace's, else the
    /// one the caller is a Member of, else the caller's Workspace's.
    pub(super) fn resolve_run(
        &self,
        target: RunTarget,
        caller: Option<PaneId>,
    ) -> Result<TeamRunId, Failure> {
        let teams = self.teams()?;
        let none = || {
            error(
                kind::NO_TEAM_RUN,
                "no Team run here; name one with --run or --workspace",
            )
        };
        match target {
            RunTarget::Run(id) => teams
                .runs
                .contains_key(&id)
                .then_some(id)
                .ok_or_else(|| error(kind::NO_TEAM_RUN, format!("no Team run has the id {id}"))),
            RunTarget::Workspace(workspace) => teams.latest(workspace).ok_or_else(none),
            RunTarget::Caller => {
                let caller = caller.ok_or_else(none)?;
                teams
                    .member_run(caller)
                    .or_else(|| {
                        let workspace = self.session.workspace_for_pane(caller)?.id();
                        teams.latest(workspace)
                    })
                    .ok_or_else(none)
            }
        }
    }

    fn going_run(&self, run: TeamRunId) -> Result<&TeamRunRecord, Failure> {
        let record = &self.teams()?.runs[&run];
        if record.ended {
            return Err(error(
                kind::TEAM_RUN_ENDED,
                format!("Team run {run} has ended"),
            ));
        }
        Ok(record)
    }

    /// Only the Leader, or someone who is none of the run's Members, may change who is in
    /// it.
    fn check_may_lead(&self, run: TeamRunId, caller: Option<PaneId>) -> Result<(), Failure> {
        let record = &self.teams()?.runs[&run];
        let Some(caller) = caller else {
            return Ok(());
        };
        let member = record.members.iter().find(|member| member.pane == caller);
        let leader = leader_of(record).map(|leader| leader.pane);
        match member {
            Some(member) if Some(member.pane) != leader => Err(error(
                kind::NOT_ALLOWED,
                "only the Leader may do this; send it a message instead",
            )),
            _ => Ok(()),
        }
    }

    /// How a message's sender reads in the log and in its recipient's prompt: a request
    /// from outside any Pane, the GUI's among them, is the user's.
    fn sender(&self, run: &TeamRunRecord, caller: Option<PaneId>) -> String {
        let Some(caller) = caller else {
            return USER.into();
        };
        if let Some(member) = run.members.iter().find(|member| member.pane == caller) {
            return member.name.clone();
        }
        if run.requester == Some(caller) {
            return "requester".into();
        }
        format!("pane-{}", caller.as_u64())
    }

    pub(super) fn run_status(&self, run: TeamRunId) -> TeamRunStatus {
        let record = &self.teams.as_ref().expect("a run implies Teams").runs[&run];
        let leader = leader_of(record).map(|leader| leader.name.clone());
        TeamRunStatus {
            id: record.id,
            team: record.team.name.clone(),
            workspace: record.workspace,
            task: record.task,
            requester: record.requester,
            members: record
                .members
                .iter()
                .map(|member| self.member_status(record, member, leader.as_deref()))
                .collect(),
            ended: record.ended,
        }
    }

    fn member_status(
        &self,
        record: &TeamRunRecord,
        member: &MemberRecord,
        leader: Option<&str>,
    ) -> MemberStatus {
        let agent = record
            .team
            .role(&member.role)
            .map_or(condr_core::AgentKind::Other, |role| role.agent);
        MemberStatus {
            name: member.name.clone(),
            role: member.role.clone(),
            agent,
            pane: member.pane,
            leader: leader == Some(member.name.as_str()),
            state: self
                .agent_info(member.pane)
                .map_or(AgentState::Unknown, |info| info.agent.state),
            queued: member.queue.len() as u32,
        }
    }

    fn team_send(
        &mut self,
        run: TeamRunId,
        caller: Option<PaneId>,
        to: &str,
        message: String,
    ) -> Result<TeamRunResponse, Failure> {
        check_message(&message)?;
        let record = self.going_run(run)?;
        let from = self.sender(record, caller);
        let recipients = recipients(record, to, &from)?;
        let entry = next_entry(record);
        let file = (message.len() > INLINE_MESSAGE_BYTES).then(|| {
            self.teams
                .as_ref()
                .expect("checked")
                .run_directory(run)
                .join("messages")
                .join(format!("{entry}.md"))
        });
        if let Some(file) = &file {
            crate::persistence::write_private_file(file, &message).map_err(|io| {
                error(
                    kind::INTERNAL_ERROR,
                    format!("cannot write {}: {io}", file.display()),
                )
            })?;
        }
        let names = recipients
            .iter()
            .map(|recipient| recipient.name().to_owned())
            .collect::<Vec<_>>();
        let teams = self.teams.as_mut().expect("checked");
        let record = teams.runs.get_mut(&run).expect("checked");
        record.log.push(TeamLogEntry {
            id: entry,
            at: now_ms(),
            event: TeamLogEvent::Message(TeamMessage {
                from,
                to: to.to_owned(),
                text: inline_prefix(&message).to_owned(),
                file,
                deliveries: names
                    .iter()
                    .map(|recipient| Delivery {
                        recipient: recipient.clone(),
                        state: DeliveryState::Waiting,
                    })
                    .collect(),
            }),
        });
        for recipient in &recipients {
            match recipient {
                Recipient::Member(name) => {
                    if let Some(member) = record.members.iter_mut().find(|m| &m.name == name) {
                        member.queue.push(entry);
                    }
                }
                Recipient::Requester => record.requester_queue.push(entry),
            }
        }
        teams.persist_run(run);
        self.publish_team_log(run, &[entry]);
        for recipient in recipients {
            self.deliver(run, recipient, true);
        }
        Ok(TeamRunResponse::Sent(TeamSent {
            run,
            recipients: names,
        }))
    }

    /// Types every message waiting for `recipient` into its Agent, as one prompt, when the
    /// Agent is at its prompt; otherwise they keep waiting. A Chat gets them as one message,
    /// and one that stopped, by an interrupt, an error or a restart, only once another is
    /// `sent`, which lets it run again as anyone's does (ADR 0115).
    fn deliver(&mut self, run: TeamRunId, recipient: Recipient, sent: bool) {
        let Some(record) = self.teams.as_ref().and_then(|teams| teams.runs.get(&run)) else {
            return;
        };
        if record.ended {
            return;
        }
        let (pane, queue) = match &recipient {
            Recipient::Member(name) => {
                let Some(member) = record.members.iter().find(|member| &member.name == name) else {
                    return;
                };
                (member.pane, member.queue.clone())
            }
            Recipient::Requester => {
                let Some(pane) = record.requester else {
                    return;
                };
                (pane, record.requester_queue.clone())
            }
        };
        if queue.is_empty() {
            return;
        }
        let Some(info) = self.agent_info(pane) else {
            return;
        };
        let ready = !info.launch_pending && info.agent.state.at_prompt();
        let in_chat = info.chat.is_some();
        let goes = if in_chat {
            let stopped = self.chats.is_paused(pane) || info.agent.state == AgentState::Error;
            if stopped { sent } else { ready }
        } else {
            let terminal = self.terminals.get(pane);
            let running = terminal.and_then(TerminalRuntime::running_agent);
            ready && running == Some(info.agent.kind)
        };
        if !goes {
            return;
        }
        let messages = queue
            .iter()
            .filter_map(|id| record.log.iter().find(|entry| entry.id == *id))
            .filter_map(|entry| match &entry.event {
                TeamLogEvent::Message(message) => Some(message),
                _ => None,
            });
        let prompt = messages
            .clone()
            .map(|message| prompt_line(record, message))
            .collect::<Vec<_>>()
            .join("\n");
        let sender = chat_sender(messages.map(|message| message.from.as_str()));
        // First, since a Chat that a message changes asks at once for what waits.
        self.waiting(run, &recipient).clear();
        let submitted = if in_chat {
            let sent = self.send_from_server(pane, prompt, sender);
            sent.map_err(|failure| failure.message)
        } else {
            let terminal = self.terminals.get(pane).expect("its Agent runs");
            terminal.submit(&prompt).map_err(|io| io.to_string())
        };
        if let Err(reason) = submitted {
            tracing::debug!(pane = pane.as_u64(), "a Team message waits: {reason}");
            *self.waiting(run, &recipient) = queue;
            return;
        }
        let at = now_ms();
        let teams = self.teams.as_mut().expect("checked");
        let record = teams.runs.get_mut(&run).expect("checked");
        for entry in record
            .log
            .iter_mut()
            .filter(|entry| queue.contains(&entry.id))
        {
            if let TeamLogEvent::Message(message) = &mut entry.event {
                for delivery in &mut message.deliveries {
                    if delivery.recipient == recipient.name() {
                        delivery.state = DeliveryState::Delivered { at };
                    }
                }
            }
        }
        teams.persist_run(run);
        self.publish_team_log(run, &queue);
    }

    /// The ids of the messages that wait for `recipient`, one of `run`'s.
    fn waiting(&mut self, run: TeamRunId, recipient: &Recipient) -> &mut Vec<u64> {
        let teams = self.teams.as_mut().expect("a run implies Teams");
        let record = teams.runs.get_mut(&run).expect("a run of theirs");
        match recipient {
            Recipient::Member(name) => {
                let mut members = record.members.iter_mut();
                let member = members.find(|member| &member.name == name);
                &mut member.expect("a Member of it").queue
            }
            Recipient::Requester => &mut record.requester_queue,
        }
    }

    /// Whether Team messages wait for the Agent in `pane`.
    pub(super) fn team_messages_wait(&self, pane: PaneId) -> bool {
        let runs = self.teams.iter().flat_map(|teams| teams.runs.values());
        runs.filter(|run| !run.ended).any(|run| {
            let mut members = run.members.iter();
            members.any(|member| member.pane == pane && !member.queue.is_empty())
                || run.requester == Some(pane) && !run.requester_queue.is_empty()
        })
    }

    fn team_remove_member(
        &mut self,
        run: TeamRunId,
        caller: Option<PaneId>,
        member: &str,
        closing: &mut Vec<PaneId>,
    ) -> Result<TeamRunResponse, Failure> {
        let record = self.going_run(run)?;
        self.check_may_lead(run, caller)?;
        let Some(found) = record.members.iter().find(|m| m.name == member) else {
            return Err(error(
                kind::MEMBER_NOT_FOUND,
                format!("Team run {run} has no Member {member}"),
            ));
        };
        if leader_of(record).is_some_and(|leader| leader.name == found.name) {
            return Err(error(
                kind::NOT_ALLOWED,
                "the Leader is not removed; stop the run instead",
            ));
        }
        closing.push(found.pane);
        Ok(TeamRunResponse::Done)
    }

    fn team_stop(
        &mut self,
        run: TeamRunId,
        caller: Option<PaneId>,
        close_members: bool,
        closing: &mut Vec<PaneId>,
    ) -> Result<TeamRunResponse, Failure> {
        let record = self.going_run(run)?;
        self.check_may_lead(run, caller)?;
        let leader = leader_of(record).map(|leader| leader.pane);
        let members = record
            .members
            .iter()
            .map(|member| member.pane)
            .filter(|pane| Some(*pane) != leader)
            .collect::<Vec<_>>();
        self.end_team_run(run);
        if close_members {
            closing.extend(members);
        }
        Ok(TeamRunResponse::Run(self.run_status(run)))
    }

    /// Ends a run: nothing more is delivered, waiting messages are undelivered, and its
    /// Panes stay, their Agents ordinary ones.
    fn end_team_run(&mut self, run: TeamRunId) {
        let Some(teams) = self.teams.as_mut() else {
            return;
        };
        let Some(record) = teams.runs.get_mut(&run) else {
            return;
        };
        if record.ended {
            return;
        }
        let mut changed = Vec::new();
        let waiting = record
            .members
            .iter_mut()
            .flat_map(|member| std::mem::take(&mut member.queue))
            .chain(std::mem::take(&mut record.requester_queue))
            .collect::<HashSet<_>>();
        for entry in record
            .log
            .iter_mut()
            .filter(|entry| waiting.contains(&entry.id))
        {
            mark_undelivered(entry, None);
            changed.push(entry.id);
        }
        record.ended = true;
        let entry = next_entry(record);
        record.log.push(TeamLogEntry {
            id: entry,
            at: now_ms(),
            event: TeamLogEvent::Ended,
        });
        changed.push(entry);
        tracing::info!(run = %run, "a Team run ended");
        teams.persist_run(run);
        self.publish_team_log(run, &changed);
    }

    /// A Pane closed (ADR 0082): a Member's leaves its run, its waiting messages
    /// undelivered; the Leader's ends the run; the requester's takes its messages along.
    pub(super) fn team_pane_closed(&mut self, pane: PaneId) {
        let Some(teams) = self.teams.as_ref() else {
            return;
        };
        let touched = teams
            .runs
            .values()
            .filter(|run| {
                run.requester == Some(pane) || run.members.iter().any(|member| member.pane == pane)
            })
            .map(|run| run.id)
            .collect::<Vec<_>>();
        for run in touched {
            let teams = self.teams.as_ref().expect("checked");
            let record = &teams.runs[&run];
            if !record.ended && leader_of(record).is_some_and(|leader| leader.pane == pane) {
                self.end_team_run(run);
            }
            let teams = self.teams.as_mut().expect("checked");
            let record = teams.runs.get_mut(&run).expect("checked");
            let mut changed = Vec::new();
            if record.requester == Some(pane) {
                record.requester = None;
                let waiting = std::mem::take(&mut record.requester_queue);
                for entry in record.log.iter_mut().filter(|e| waiting.contains(&e.id)) {
                    mark_undelivered(entry, Some("requester"));
                    changed.push(entry.id);
                }
            }
            if let Some(index) = record.members.iter().position(|member| member.pane == pane) {
                let member = record.members.remove(index);
                if !record.ended {
                    for entry in record
                        .log
                        .iter_mut()
                        .filter(|e| member.queue.contains(&e.id))
                    {
                        mark_undelivered(entry, Some(&member.name));
                        changed.push(entry.id);
                    }
                    let entry = next_entry(record);
                    record.log.push(TeamLogEntry {
                        id: entry,
                        at: now_ms(),
                        event: TeamLogEvent::Left {
                            member: member.name,
                        },
                    });
                    changed.push(entry);
                }
            }
            teams.persist_run(run);
            self.publish_team_log(run, &changed);
        }
    }

    /// Workspaces closed: their runs end, and a run without a Task goes with its Workspace;
    /// their Team log watches end with `workspace_not_found`.
    pub(super) fn team_workspaces_closed(&mut self) {
        for watches in self.team_log_watches.values_mut() {
            for watch in watches.extract_if(.., |watch| {
                self.session.workspace(watch.workspace).is_none()
            }) {
                // A connection that must close finds out on its own loop.
                let _ = watch
                    .stream
                    .fail(unknown_workspace("the Workspace was closed".into()));
            }
        }
        let Some(teams) = self.teams.as_ref() else {
            return;
        };
        let gone = teams
            .runs
            .values()
            .filter(|run| self.session.workspace(run.workspace).is_none())
            .map(|run| (run.id, run.task.is_none()))
            .collect::<Vec<_>>();
        for (run, without_task) in gone {
            self.end_team_run(run);
            if without_task {
                self.teams.as_mut().expect("checked").forget(run);
            }
        }
    }

    /// A Task archived or deleted takes its Team runs with it (ADR 0082).
    pub(super) fn forget_task_team_runs(&mut self, task: condr_core::TaskId) {
        let Some(teams) = self.teams.as_mut() else {
            return;
        };
        let runs = teams
            .runs
            .values()
            .filter(|run| run.task == Some(task))
            .map(|run| run.id)
            .collect::<Vec<_>>();
        for run in runs {
            self.end_team_run(run);
            self.teams.as_mut().expect("checked").forget(run);
        }
    }

    /// After a restart: Panes that did not come back leave their runs, as closing does.
    pub(super) fn release_lost_team_panes(&mut self) {
        let Some(teams) = self.teams.as_ref() else {
            return;
        };
        let lost = teams
            .runs
            .values()
            .flat_map(|run| {
                run.members
                    .iter()
                    .map(|member| member.pane)
                    .chain(run.requester)
            })
            .filter(|pane| self.session.pane(*pane).is_none())
            .collect::<HashSet<_>>();
        for pane in lost {
            self.team_pane_closed(pane);
        }
        self.team_workspaces_closed();
    }

    /// An Agent's state changed in `pane`: whatever waits for it may go now, and every
    /// watcher of its run sees the new state.
    pub(super) fn team_agent_changed(&mut self, pane: PaneId) {
        let Some(teams) = self.teams.as_ref() else {
            return;
        };
        let touched = teams
            .runs
            .values()
            .filter(|run| !run.ended)
            .filter_map(|run| {
                if let Some(member) = run.members.iter().find(|member| member.pane == pane) {
                    Some((run.id, Recipient::Member(member.name.clone())))
                } else {
                    (run.requester == Some(pane)).then_some((run.id, Recipient::Requester))
                }
            })
            .collect::<Vec<_>>();
        for (run, recipient) in touched {
            self.deliver(run, recipient, false);
            self.publish_team_log(run, &[]);
        }
    }

    /// Watches the Workspace's Team log for `client_id`: its run now, whole, then each
    /// change. Says whether the connection must close.
    fn watch_team_log(
        &mut self,
        client_id: u64,
        workspace: WorkspaceId,
        mut stream: Watch<TeamLogUpdate>,
    ) -> bool {
        if self.session.workspace(workspace).is_none() {
            return stream.fail(unknown_workspace("unknown Workspace".into()));
        }
        let close = stream.send(self.team_log_reset(workspace));
        if stream.is_open() {
            self.team_log_watches
                .entry(client_id)
                .or_default()
                .push(TeamLogWatch { workspace, stream });
        }
        close
    }

    /// The watch `id` of `client_id`, which its Client cancelled.
    pub(super) fn take_team_log_watch(
        &mut self,
        client_id: u64,
        id: u64,
    ) -> Option<Watch<TeamLogUpdate>> {
        let watches = self.team_log_watches.get_mut(&client_id)?;
        let index = watches
            .iter()
            .position(|watch| watch.stream.id() == Some(id))?;
        Some(watches.swap_remove(index).stream)
    }

    /// Drops every Team log watch of `client_id` unanswered: its connection is gone, or a
    /// 0.3.3 Client replaced its set, which has no end to hear.
    pub(super) fn forget_team_log_watches(&mut self, client_id: u64) {
        for watch in self.team_log_watches.remove(&client_id).unwrap_or_default() {
            watch.stream.forget();
        }
    }

    /// Sends `update` to every watch of `workspace`, dropping those it ended.
    fn send_team_log(&mut self, workspace: WorkspaceId, update: &TeamLogUpdate) {
        for watches in self.team_log_watches.values_mut() {
            for watch in watches
                .iter_mut()
                .filter(|watch| watch.workspace == workspace)
            {
                // A connection that must close finds out on its own loop.
                let _ = watch.stream.send(update.clone());
            }
            watches.retain(|watch| watch.stream.is_open());
        }
    }

    fn team_log_reset(&self, workspace: WorkspaceId) -> TeamLogUpdate {
        let run = self
            .teams
            .as_ref()
            .and_then(|teams| teams.latest(workspace));
        TeamLogUpdate {
            workspace,
            run: run.map(|run| self.run_status(run)),
            entries: run
                .map(|run| self.teams.as_ref().expect("checked").runs[&run].log.clone())
                .unwrap_or_default(),
            reset: true,
        }
    }

    /// Tells every watcher of the run's Workspace its status and the entries `changed`; a
    /// run that is no longer the Workspace's latest is not shown, and one that just became
    /// it is sent whole.
    fn publish_team_log(&mut self, run: TeamRunId, changed: &[u64]) {
        let Some(record) = self.teams.as_ref().and_then(|teams| teams.runs.get(&run)) else {
            return;
        };
        let workspace = record.workspace;
        let watched = self
            .team_log_watches
            .values()
            .flatten()
            .any(|watch| watch.workspace == workspace);
        if !watched {
            return;
        }
        let latest = self
            .teams
            .as_ref()
            .and_then(|teams| teams.latest(workspace));
        if latest != Some(run) {
            return;
        }
        let update = TeamLogUpdate {
            workspace,
            run: Some(self.run_status(run)),
            entries: record
                .log
                .iter()
                .filter(|entry| changed.contains(&entry.id))
                .cloned()
                .collect(),
            reset: false,
        };
        self.send_team_log(workspace, &update);
    }

    /// Starts a run's record once its Leader's command is typed.
    pub(super) fn begin_team_run(&mut self, record: TeamRunRecord) {
        let run = record.id;
        let workspace = record.workspace;
        let teams = self.teams.as_mut().expect("a Start implies Teams");
        teams.starting.remove(&workspace);
        teams.runs.insert(run, record);
        teams.persist_run(run);
        tracing::info!(run = %run, workspace = workspace.as_u64(), "a Team run started");
        let update = self.team_log_reset(workspace);
        self.send_team_log(workspace, &update);
    }

    /// Adds a Member whose command was just typed, unless its run ended meanwhile.
    pub(super) fn join_team_run(
        &mut self,
        run: TeamRunId,
        tab: TabId,
        member: MemberRecord,
        entries: Vec<TeamLogEvent>,
    ) {
        let teams = self.teams.as_mut().expect("a Member implies Teams");
        if let Some(adding) = teams.adding.get_mut(&run) {
            *adding = adding.saturating_sub(1);
        }
        let Some(record) = teams.runs.get_mut(&run).filter(|record| !record.ended) else {
            return;
        };
        let mut changed = Vec::new();
        for event in entries {
            let id = next_entry(record);
            record.log.push(TeamLogEntry {
                id,
                at: now_ms(),
                event,
            });
            changed.push(id);
        }
        record.members.push(member);
        if !record.tabs.contains(&tab) {
            record.tabs.push(tab);
        }
        teams.persist_run(run);
        self.publish_team_log(run, &changed);
    }
}

fn not_found(team: &str) -> Failure {
    error(kind::TEAM_NOT_FOUND, format!("no Team is named {team}"))
}

/// Who `to` names in `run`, without the sender itself.
fn recipients(run: &TeamRunRecord, to: &str, from: &str) -> Result<Vec<Recipient>, Failure> {
    let missing = || {
        error(
            kind::MEMBER_NOT_FOUND,
            format!("Team run {} has no {to} to send to", run.id),
        )
    };
    let found = match to {
        "requester" => {
            run.requester.ok_or_else(missing)?;
            vec![Recipient::Requester]
        }
        "leader" => vec![Recipient::Member(
            leader_of(run).ok_or_else(missing)?.name.clone(),
        )],
        name => {
            let members = run
                .members
                .iter()
                .filter(|member| member.name == name || member.role == name)
                .filter(|member| member.name != from)
                .map(|member| Recipient::Member(member.name.clone()))
                .collect::<Vec<_>>();
            if members.is_empty() {
                return Err(missing());
            }
            members
        }
    };
    Ok(found)
}

/// One message's line in its recipient's prompt.
fn prompt_line(run: &TeamRunRecord, message: &TeamMessage) -> String {
    let from = match message.from.as_str() {
        USER => "the user".to_owned(),
        "requester" => match run.requester {
            Some(pane) => format!("requester (Pane {})", pane.as_u64()),
            None => "requester".to_owned(),
        },
        sender => match run.members.iter().find(|member| member.name == sender) {
            Some(member) => format!("{sender} (Pane {})", member.pane.as_u64()),
            None => sender.replace("pane-", "Pane "),
        },
    };
    match &message.file {
        Some(file) => format!(
            "[team · from {from}] Read {}: it holds the message.",
            file.display()
        ),
        None => format!("[team · from {from}] {}", message.text),
    }
}

/// Who a Chat says its Team messages came from, several as one.
fn chat_sender<'a>(from: impl Iterator<Item = &'a str>) -> Sender {
    let mut names: Vec<&str> = Vec::new();
    for name in from {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    if names == [USER] {
        return Sender::user(Origin::Server);
    }
    Sender {
        kind: SenderKind::TeamMember,
        name: Some(names.join(", ")),
        origin: Origin::Server,
    }
}

/// Marks `recipient`'s waiting delivery in `entry` undelivered, or every waiting one.
fn mark_undelivered(entry: &mut TeamLogEntry, recipient: Option<&str>) {
    if let TeamLogEvent::Message(message) = &mut entry.event {
        for delivery in &mut message.deliveries {
            if delivery.state == DeliveryState::Waiting
                && recipient.is_none_or(|name| delivery.recipient == name)
            {
                delivery.state = DeliveryState::Undelivered;
            }
        }
    }
}

/// One `TeamService` Call (ADR 0104), to a Server that keeps Teams: `calls` answers the
/// others. `StartTeam` and an `AddMember` wait for a shell, so they run off the Client's
/// loop; everything else answers under the lock. Says whether the connection must close.
pub(super) fn serve(requester: &Requester, call: TeamCall) -> bool {
    let state = || requester.state.lock().or_abort();
    match call {
        TeamCall::ListTeams((), respond) => {
            let result = state().list_teams();
            respond.answer(result)
        }
        TeamCall::GetTeam(name, respond) => {
            let result = state().get_team(&name);
            respond.answer(result)
        }
        TeamCall::SetTeam(team, respond) => {
            let result = state().set_team(team);
            respond.answer(result)
        }
        TeamCall::DeleteTeam(name, respond) => {
            let result = state().delete_team(&name);
            respond.answer(result)
        }
        TeamCall::StartTeam(start, respond) => {
            let (state, lifecycle) = (
                Arc::clone(&requester.state),
                Arc::clone(&requester.lifecycle),
            );
            thread::spawn(move || {
                let TeamStart {
                    team,
                    workspace,
                    message,
                    caller,
                } = start;
                respond.answer(start::run(&lifecycle, || {
                    start::start(&state, &lifecycle, &team, workspace, message, caller)
                }));
            });
            false
        }
        TeamCall::ActOnTeamRun(
            TeamRunRequest {
                target,
                caller,
                action: RunAction::AddMember { role, message },
            },
            respond,
        ) => {
            let (state, lifecycle) = (
                Arc::clone(&requester.state),
                Arc::clone(&requester.lifecycle),
            );
            thread::spawn(move || {
                let added = start::run(&lifecycle, || {
                    start::add_member(&state, &lifecycle, target, caller, &role, message)
                });
                respond.answer(added.map(TeamRunResponse::Member));
            });
            false
        }
        TeamCall::ActOnTeamRun(request, respond) => act_on_run(requester, request, respond),
        TeamCall::WatchTeamLog(WorkspaceQuery { workspace_id }, stream) => {
            state().watch_team_log(requester.client_id, workspace_id, stream)
        }
    }
}

/// An action on a run under the lock; the Panes it closes close after it, off the lock.
fn act_on_run(
    requester: &Requester,
    request: TeamRunRequest,
    respond: Respond<TeamRunResponse>,
) -> bool {
    let Requester {
        state, lifecycle, ..
    } = requester;
    let closes = matches!(
        request.action,
        RunAction::RemoveMember { .. }
            | RunAction::Stop {
                close_members: true
            }
    );
    if closes && lifecycle.is_stopping() {
        return respond.fail(stopping());
    }
    let mut closing = Vec::new();
    let result = state
        .lock()
        .or_abort()
        .act_on_team_run(request, &mut closing);
    let layouts = Layouts::own(state, lifecycle);
    for pane_id in closing {
        // Gone already, or the Server began to stop: the Pane is no longer the run's.
        if let Err(reason) = layouts.apply(LayoutCommand::ClosePane { pane_id }) {
            tracing::warn!(
                pane = pane_id.as_u64(),
                "a Team's Pane stays open: {reason}"
            );
        }
    }
    respond.answer(result)
}
