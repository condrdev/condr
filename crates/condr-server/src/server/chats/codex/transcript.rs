//! Codex's threads, Turns and items as the Chat's (ADR 0115), the same whether they arrive as
//! they happen or are read again from its record.

use super::items::{self, Roots};
use super::requests;
use super::wire::{Item, Kind};
use crate::server::chats::adapter::{Event, Output};
use condr_core::chat::{
    Entry, EntryContent, EntryId, EntryStatus, Marker, MarkerKind, MessageId, RequestContent,
    RequestOutcome, RequestState, RunningStep, TodoItem, TodoStatus, ToolCategory, ToolDiff,
    TurnId, TurnOutcome, summary_line,
};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};

/// How the approval of a plan reads in the conversation, as the CLI's own does.
pub(super) const CARRY_OUT: &str = "Implement the plan.";

#[derive(Default)]
pub(super) struct Transcript {
    pub(super) roots: Roots,
    turn: Option<OpenTurn>,
    /// By their threads.
    subagents: HashMap<String, Subagent>,
    /// The items whose text may still grow, by id.
    growing: HashMap<String, Growing>,
    /// The Requests that hold nothing up: a question in a message, and a plan.
    open: Vec<Entry>,
    /// The commands that run, which may outlive their Turn.
    commands: Vec<Command>,
    /// What a file change under way would change, for the approval that only names it.
    changes: HashMap<String, Vec<ToolDiff>>,
    /// The messages sent of which the conversation has not told yet.
    sent: Vec<Sent>,
    /// The message the next Turn is for.
    next: Option<MessageId>,
    /// Between the start of a code review and its end.
    reviewing: bool,
}

struct Command {
    /// Its item's.
    id: String,
    /// `None` is the Chat's own.
    thread: Option<String>,
    title: String,
    /// The Turn that started it is over, so it is a background task (ADR 0121).
    left: bool,
    /// Someone stops it.
    stopped: bool,
}

struct OpenTurn {
    id: String,
    /// `turn/started` names a second Turn inside a review's.
    review: bool,
    /// Something of it is there already, so a message now joins it.
    begun: bool,
    plan: Option<Entry>,
    /// Its thread is idle again.
    idle: bool,
    ended: Option<Ended>,
    /// The last failure Codex told of.
    error: Option<String>,
}

pub(super) struct Ended {
    pub outcome: TurnOutcome,
    pub detail: Option<String>,
    pub at: Option<u64>,
}

struct Subagent {
    /// The call that started it.
    call: Entry,
    active: bool,
}

struct Sent {
    id: MessageId,
    steered: bool,
    /// The Chat has its Entry; the adapter's own messages get theirs when they arrive.
    chat: bool,
}

enum Growing {
    /// Shown once it has any text: much of what a model thinks never gets any.
    Waiting(Box<Entry>),
    Shown,
}

pub(super) fn entry(id: impl Into<String>, content: EntryContent, summary: String) -> Entry {
    Entry {
        id: EntryId::new(id),
        order: 0,
        turn: None,
        parent: None,
        at: None,
        ended_at: None,
        status: EntryStatus::Completed,
        summary,
        cut: None,
        content,
    }
}

impl Transcript {
    pub(super) fn new(roots: Roots) -> Self {
        Self {
            roots,
            ..Self::default()
        }
    }

    /// A message is on its way: it begins a Turn, or joins the present one.
    pub(super) fn sent(&mut self, id: MessageId, steered: bool, chat: bool) {
        self.sent.push(Sent { id, steered, chat });
    }

    /// The Turn that begins next is this message's.
    pub(super) fn expect(&mut self, message: MessageId) {
        self.next = Some(message);
    }

    /// A Turn is about to begin.
    pub(super) fn expects(&self) -> bool {
        self.next.is_some()
    }

    /// It was refused: it is nowhere. `false` when its Turn's end said so already.
    pub(super) fn refused(&mut self, id: MessageId) -> bool {
        self.next.take_if(|next| *next == id);
        let waiting = self.sent.len();
        self.sent.retain(|sent| sent.id != id);
        self.sent.len() < waiting
    }

    /// No Turn began with a message. One of its own that failed says why and, unlike a line,
    /// holds the Chat's queue, which would send the message again at once.
    pub(super) fn not_begun(&mut self, error: String, out: &mut Output) {
        if self.turn.is_some() {
            return self.say(MarkerKind::Failed, error, out);
        }
        self.begin(&uuid::Uuid::now_v7().to_string(), false, None, out);
        if let Some(turn) = &mut self.turn {
            turn.ended = Some(Ended {
                outcome: TurnOutcome::Failed,
                detail: Some(error),
                at: None,
            });
        }
        self.end(out);
    }

    pub(super) fn turn(&self) -> Option<&str> {
        self.turn.as_ref().map(|turn| turn.id.as_str())
    }

    /// Whether Codex takes a message into the Turn under way: not into one that only its
    /// subagents hold open, which for Codex is over.
    pub(super) fn steers(&self) -> bool {
        !self.turn.as_ref().is_some_and(|turn| turn.idle) || self.at_work().next().is_none()
    }

    /// The commands that outlived the Turn that started them.
    pub(super) fn background(&self) -> Vec<RunningStep> {
        let left = self.commands.iter().filter(|command| command.left);
        let steps = left.map(|command| RunningStep::new(EntryId::new(&command.id), &command.title));
        steps.collect()
    }

    /// Someone stops the command `step`, which is in this thread.
    pub(super) fn stop(&mut self, step: &EntryId) -> Option<Option<String>> {
        let command = self.command(step)?;
        command.stopped = true;
        Some(command.thread.clone())
    }

    /// The command goes on all the same.
    pub(super) fn not_stopped(&mut self, step: &EntryId) {
        if let Some(command) = self.command(step) {
            command.stopped = false;
        }
    }

    fn command(&mut self, step: &EntryId) -> Option<&mut Command> {
        let mut commands = self.commands.iter_mut();
        commands.find(|command| command.id == step.as_str())
    }

    /// The threads at work of the subagent that the call `step` started.
    pub(super) fn threads_of(&self, step: &EntryId) -> Vec<String> {
        let of = self.subagents.iter();
        let of = of.filter(|(_, agent)| agent.active && agent.call.id == *step);
        of.map(|(thread, _)| thread.clone()).collect()
    }

    /// The threads of the subagents at work.
    pub(super) fn at_work(&self) -> impl Iterator<Item = &str> {
        let active = self.subagents.iter().filter(|(_, agent)| agent.active);
        active.map(|(thread, _)| thread.as_str())
    }

    pub(super) fn begin(&mut self, id: &str, review: bool, at: Option<u64>, out: &mut Output) {
        if self.turn() == Some(id) {
            // A message that was to begin one joined this.
            self.next = None;
            return;
        }
        self.end(out);
        let message = self.next.take();
        self.reviewing = false;
        self.turn = Some(OpenTurn {
            id: id.to_owned(),
            review,
            begun: false,
            plan: None,
            idle: false,
            ended: None,
            error: None,
        });
        out.event(Event::TurnStarted {
            id: TurnId::new(id),
            message,
            at,
        });
    }

    /// `turn/started`: a Turn is there already when it was a message's.
    pub(super) fn started(&mut self, id: &str, out: &mut Output) {
        if !self.turn.as_ref().is_some_and(|turn| turn.review) {
            self.begin(id, false, None, out);
        }
    }

    /// `turn/completed`. The thread's idle ends the Turn, not this, but only this says how it
    /// went, and it comes last of the thread's own.
    pub(super) fn completed(&mut self, id: &str, mut ended: Ended, out: &mut Output) {
        let Some(turn) = self.turn.as_mut().filter(|turn| turn.id == id) else {
            return;
        };
        if ended.outcome == TurnOutcome::Failed && ended.detail.is_none() {
            ended.detail = turn.error.take();
        }
        turn.ended = Some(ended);
        self.settle(out);
    }

    /// Ends the Turn once its thread is idle, has said how it went, and no subagent works on.
    fn settle(&mut self, out: &mut Output) {
        let done = |turn: &OpenTurn| turn.idle && turn.ended.is_some();
        if self.turn.as_ref().is_some_and(done) && self.at_work().next().is_none() {
            self.end(out);
        }
    }

    /// Someone interrupts the Turn, whose own thread may have ended well by now.
    pub(super) fn interrupted(&mut self) {
        if let Some(ended) = self.turn.as_mut().and_then(|turn| turn.ended.as_mut()) {
            ended.outcome = TurnOutcome::Interrupted;
        }
    }

    pub(super) fn failure(&mut self, message: String) {
        if let Some(turn) = &mut self.turn {
            turn.error = Some(message);
        }
    }

    pub(super) fn status(&mut self, active: bool, out: &mut Output) {
        let Some(turn) = &mut self.turn else {
            return;
        };
        if active {
            // Idle in between, and nothing said how that Turn went.
            if turn.idle && turn.ended.is_none() {
                self.end(out);
            }
        } else {
            turn.idle = true;
            self.settle(out);
        }
    }

    /// Ends the Turn under way, if any.
    pub(super) fn end(&mut self, out: &mut Output) {
        let Some(turn) = self.turn.take() else {
            return;
        };
        let ended = turn.ended.unwrap_or(Ended {
            outcome: TurnOutcome::Unknown,
            detail: turn.error,
            at: None,
        });
        // The plan stands to be judged now that the Agent waits for that.
        if let Some(plan) = turn.plan
            && ended.outcome == TurnOutcome::Completed
        {
            self.ask(requests::plan(plan), out);
        }
        // Before the end, which stands for all that was sent into the Turn. The next Turn's own
        // message is still on its way.
        let next = self.next;
        for sent in self.sent.extract_if(.., |sent| Some(sent.id) != next) {
            // Without a trace of it Codex dropped it: always a steered one, and one that was to
            // begin the Turn unless that went well, when a hook of the user's kept it back.
            if sent.chat && (sent.steered || ended.outcome != TurnOutcome::Completed) {
                out.event(Event::Undelivered(sent.id));
            }
        }
        for command in &mut self.commands {
            command.left = true;
        }
        // shortcut: a step of a subagent's shows as over until it says more; name each open
        // child here too if that is ever noticed.
        let agents = self.subagents.values().filter(|agent| agent.active);
        let commands = self
            .commands
            .iter()
            .map(|command| EntryId::new(&command.id));
        out.event(Event::TurnEnded {
            id: TurnId::new(&turn.id),
            outcome: ended.outcome,
            detail: ended.detail,
            at: ended.at,
            goes_on: agents
                .map(|agent| agent.call.id.clone())
                .chain(commands)
                .collect(),
        });
    }

    /// Where an item of `thread` belongs, `None` being the Chat's own: nowhere when it is of a
    /// thread nothing told of.
    pub(super) fn place(
        &self,
        thread: Option<&str>,
        turn: &str,
    ) -> Option<(Option<TurnId>, Option<EntryId>)> {
        match thread {
            Some(thread) => {
                let call = &self.subagents.get(thread)?.call;
                Some((call.turn.clone(), Some(call.id.clone())))
            }
            None => {
                let within = match &self.turn {
                    Some(turn) if self.reviewing || turn.review => turn.id.as_str(),
                    _ => turn,
                };
                Some(((!within.is_empty()).then(|| TurnId::new(within)), None))
            }
        }
    }

    /// A Request that holds nothing up, which waits until it is answered or passed over.
    fn ask(&mut self, request: Entry, out: &mut Output) {
        self.open.push(request.clone());
        out.event(Event::Put(Box::new(request)));
    }

    /// The Requests an earlier process left open.
    pub(super) fn take_on(&mut self, requests: Vec<Entry>) {
        self.open = requests;
    }

    /// The open Request with this id, which is answered now.
    pub(super) fn take_open(&mut self, id: &EntryId) -> Option<Entry> {
        let index = self.open.iter().position(|entry| entry.id == *id)?;
        Some(self.open.remove(index))
    }

    /// A new message passes over what waited without holding the Agent up.
    pub(super) fn pass_over(&mut self, out: &mut Output) {
        for request in std::mem::take(&mut self.open) {
            close(request, RequestState::Withdrawn, out);
        }
    }

    /// An item began (`running`), or is there whole.
    pub(super) fn item(
        &mut self,
        thread: Option<&str>,
        turn: &str,
        item: Item,
        running: bool,
        out: &mut Output,
    ) {
        let Some((turn, parent)) = self.place(thread, turn) else {
            tracing::debug!("Codex told of an item in a thread it never named");
            return;
        };
        let place = |entry: Entry| Entry {
            turn: turn.clone(),
            parent: parent.clone(),
            at: item.started,
            ended_at: item.completed,
            status: if running {
                EntryStatus::Running
            } else {
                entry.status
            },
            ..entry
        };
        let put = |entry: Entry, out: &mut Output| out.event(Event::Put(Box::new(place(entry))));
        // Asked for later, each would take a process of its own.
        for (image, source) in items::images(&item) {
            out.event(Event::Image {
                id: image.id,
                mime: image.mime,
                source,
            });
        }
        let text = |content: fn(String) -> EntryContent, text: &str| {
            entry(&item.id, content(text.to_owned()), summary_line(text))
        };
        match &item.kind {
            Kind::User(user) => {
                let steered = self.turn.as_ref().is_some_and(|turn| turn.begun);
                // A review's own instructions to its reviewer.
                if running || (self.reviewing && user.client_id.is_none()) {
                    return;
                }
                let (id, message) = items::message_id(&item);
                let sent = message.and_then(|message| {
                    let index = self.sent.iter().position(|sent| sent.id == message)?;
                    Some(self.sent.remove(index))
                });
                if let Some(turn) = &mut self.turn {
                    turn.begun = true;
                }
                if sent.is_some_and(|sent| sent.chat) {
                    return;
                }
                let Some((user, summary)) = items::user(&item, steered) else {
                    return;
                };
                if let Some(answers) = requests::question_replies(&summary, &user.parts) {
                    for (id, answer) in answers {
                        if let Some(request) = self.take_open(&id) {
                            close(request, answered(RequestOutcome::Answered, answer), out);
                        }
                    }
                    return;
                }
                if parent.is_none() {
                    for request in std::mem::take(&mut self.open) {
                        let approved = summary == CARRY_OUT && requests::is_plan(&request);
                        let state = if approved {
                            answered(RequestOutcome::Allowed, String::new())
                        } else {
                            RequestState::Withdrawn
                        };
                        close(request, state, out);
                    }
                }
                put(entry(id.as_str(), EntryContent::User(user), summary), out);
                return;
            }
            Kind::ReviewEnded => self.reviewing = false,
            // The reviewer's findings as data, which the end of the review says in words.
            Kind::Answer(_) if self.reviewing => {}
            Kind::Answer(answer) if answer.questions.as_ref().is_some_and(|q| !q.is_empty()) => {
                if !running {
                    let request = place(requests::async_question(&item.id, answer));
                    self.ask(request, out);
                }
            }
            Kind::Answer(answer) => {
                let entry = text(|text| EntryContent::Answer { text }, &answer.text);
                self.grow(place(entry), running, out);
            }
            Kind::Plan(plan) => {
                let entry = place(text(|text| EntryContent::Answer { text }, &plan.text));
                if let Some(turn) = &mut self.turn
                    && parent.is_none()
                    && !running
                {
                    turn.plan = Some(entry.clone());
                }
                self.grow(entry, running, out);
            }
            Kind::Reasoning(reasoning) => {
                let said = if reasoning.summary.is_empty() {
                    &reasoning.content
                } else {
                    &reasoning.summary
                };
                let entry = text(|text| EntryContent::Thought { text }, &said.join("\n\n"));
                self.grow(place(entry), running, out);
            }
            Kind::Activity(activity) if matches!(&*activity.kind, "completed" | "interrupted") => {
                self.subagent_ended(
                    &activity.agent_thread_id,
                    items::status(&activity.kind),
                    out,
                );
            }
            _ => {
                if let Some((content, summary)) = items::marker(&item) {
                    self.reviewing |= matches!(item.kind, Kind::ReviewBegan(_));
                    put(entry(&item.id, content, summary), out);
                } else if let Some((tool, status)) = items::tool(&item, &self.roots) {
                    self.tool(&item, thread, (tool, status), &place, running, out);
                } else {
                    let kind = match &item.kind {
                        Kind::Unknown(kind) => kind.clone(),
                        Kind::Activity(activity) => format!("subAgentActivity {}", activity.kind),
                        _ => String::new(),
                    };
                    let summary = summary_line(&kind);
                    let unknown = entry(&item.id, EntryContent::Unknown { kind }, summary);
                    // It is there; how it went only a newer build could say.
                    put(
                        Entry {
                            status: EntryStatus::Unknown,
                            ..unknown
                        },
                        out,
                    );
                }
            }
        }
        if let Some(turn) = &mut self.turn {
            turn.begun = true;
        }
    }

    fn tool(
        &mut self,
        item: &Item,
        thread: Option<&str>,
        (mut tool, mut status): (condr_core::chat::ToolCall, EntryStatus),
        place: &dyn Fn(Entry) -> Entry,
        running: bool,
        out: &mut Output,
    ) {
        if matches!(item.kind, Kind::Command(_)) {
            let before = self.commands.iter().position(|known| known.id == item.id);
            if !running {
                let before = before.map(|index| self.commands.remove(index));
                // Codex says that it failed, with a code of its own.
                if before.is_some_and(|command| command.stopped) && status == EntryStatus::Failed {
                    status = EntryStatus::Interrupted;
                    tool.exit_code = None;
                }
            } else if before.is_none() {
                self.commands.push(Command {
                    id: item.id.clone(),
                    thread: thread.map(str::to_owned),
                    title: tool.title.clone(),
                    left: false,
                    stopped: false,
                });
            }
        }
        if running {
            self.growing.insert(item.id.clone(), Growing::Shown);
            if !tool.diffs.is_empty() {
                self.changes.insert(item.id.clone(), tool.diffs.clone());
            }
        } else {
            self.growing.remove(&item.id);
            self.changes.remove(&item.id);
        }
        let subagent = tool.category == ToolCategory::Subagent;
        let summary = items::tool_summary(&tool);
        let mut call = place(Entry {
            status,
            ..entry(&item.id, EntryContent::Tool(tool), summary)
        });
        if subagent && status != EntryStatus::Failed {
            // The call is over at once, and stands for what it started.
            call.status = EntryStatus::Running;
            call.ended_at = None;
            for thread in started_threads(&item.kind) {
                self.subagents.entry(thread).or_insert_with(|| Subagent {
                    call: call.clone(),
                    active: false,
                });
            }
        }
        out.event(Event::Put(Box::new(call)));
    }

    /// Shows an Entry whose text grows: from its first text on, then whole.
    fn grow(&mut self, entry: Entry, running: bool, out: &mut Output) {
        let id = entry.id.as_str().to_owned();
        if running {
            self.growing.insert(id, Growing::Waiting(Box::new(entry)));
            return;
        }
        let shown = matches!(self.growing.remove(&id), Some(Growing::Shown));
        if shown || entry.growing_text().is_some_and(|text| !text.is_empty()) {
            out.event(Event::Put(Box::new(entry)));
        }
    }

    /// More of an item's text.
    pub(super) fn append(&mut self, item: &str, text: &str, out: &mut Output) {
        if text.is_empty() {
            return;
        }
        // A review's findings are not shown, nor what has no beginning.
        let Some(growing) = self.growing.get_mut(item) else {
            return;
        };
        match std::mem::replace(growing, Growing::Shown) {
            Growing::Waiting(mut entry) => {
                entry.summary = summary_line(text);
                if let Some(growing) = entry.growing_text_mut() {
                    text.clone_into(growing);
                }
                out.event(Event::Put(entry));
            }
            Growing::Shown => out.event(Event::Append {
                id: EntryId::new(item),
                text: text.to_owned(),
            }),
        }
    }

    /// The next part of a thought, which stands apart from the last one.
    pub(super) fn next_part(&mut self, item: &str, out: &mut Output) {
        if matches!(self.growing.get(item), Some(Growing::Shown)) {
            self.append(item, "\n\n", out);
        }
    }

    pub(super) fn changes(&self, item: &str) -> Vec<ToolDiff> {
        self.changes.get(item).cloned().unwrap_or_default()
    }

    pub(super) fn subagent_active(&mut self, thread: &str, active: bool, out: &mut Output) {
        let Some(agent) = self.subagents.get_mut(thread) else {
            return;
        };
        agent.active = active;
        // Spoken to again after it was done.
        if active && agent.call.status != EntryStatus::Running {
            agent.call.status = EntryStatus::Running;
            out.event(Event::Put(Box::new(agent.call.clone())));
        }
        if !active {
            self.settle(out);
        } else if self.turn.is_none() && self.next.is_none() {
            // Work is a Turn, though its thread is idle, unless a message's is about to begin.
            self.begin(&uuid::Uuid::now_v7().to_string(), false, None, out);
            if let Some(turn) = &mut self.turn {
                turn.idle = true;
                turn.ended = Some(Ended {
                    outcome: TurnOutcome::Completed,
                    detail: None,
                    at: None,
                });
            }
        }
    }

    pub(super) fn subagent_ended(&mut self, thread: &str, status: EntryStatus, out: &mut Output) {
        if let Some(agent) = self.subagents.get_mut(thread)
            && agent.call.status != status
        {
            agent.call.status = status;
            out.event(Event::Put(Box::new(agent.call.clone())));
        }
    }

    /// The record has no more: what it does not say of its subagents is unknown.
    pub(super) fn loaded(&mut self, out: &mut Output) {
        self.end(out);
        for agent in self.subagents.values_mut() {
            if agent.call.status == EntryStatus::Running {
                agent.call.status = EntryStatus::Unknown;
                out.event(Event::Put(Box::new(agent.call.clone())));
            }
        }
    }

    /// The present to-do list, and its place in the conversation, which Codex's record does
    /// not keep.
    pub(super) fn todo(&mut self, turn: &str, items: Vec<TodoItem>, out: &mut Output) {
        let now = items
            .iter()
            .find(|item| item.status == TodoStatus::Running)
            .or(items.last());
        let summary = summary_line(now.map_or("", |item| &item.text));
        out.event(Event::Todo(items.clone()));
        out.event(Event::Put(Box::new(Entry {
            turn: Some(TurnId::new(turn)),
            ..entry(format!("todo:{turn}"), EntryContent::Todo(items), summary)
        })));
    }

    /// One line of the adapter's own, or of Codex's outside the conversation.
    pub(super) fn say(&self, kind: MarkerKind, text: String, out: &mut Output) {
        self.say_as(uuid::Uuid::now_v7().to_string(), kind, text, out);
    }

    /// What Codex tells as it starts and again, as another kind of warning, for each
    /// conversation it opens: the same words stay one Entry until a Turn begins or ends.
    pub(super) fn say_once(&self, kind: MarkerKind, text: String, out: &mut Output) {
        let mut hasher = DefaultHasher::new();
        (self.turn(), &text).hash(&mut hasher);
        self.say_as(format!("said-{:x}", hasher.finish()), kind, text, out);
    }

    fn say_as(&self, id: String, kind: MarkerKind, text: String, out: &mut Output) {
        let summary = summary_line(&text);
        out.event(Event::Put(Box::new(Entry {
            turn: self.turn().map(TurnId::new),
            ..entry(
                id,
                EntryContent::Marker(Marker {
                    kind,
                    text,
                    by: None,
                }),
                summary,
            )
        })));
    }
}

/// The threads an item started a subagent in.
pub(super) fn started_threads(kind: &Kind) -> Vec<String> {
    match kind {
        Kind::Activity(activity) if activity.kind == "started" => {
            vec![activity.agent_thread_id.clone()]
        }
        Kind::Agent(agent) if agent.tool == "spawnAgent" => agent.receiver_thread_ids.clone(),
        _ => Vec::new(),
    }
}

fn answered(outcome: RequestOutcome, text: String) -> RequestState {
    RequestState::Answered {
        outcome,
        by: None,
        text,
    }
}

pub(super) fn close(mut request: Entry, state: RequestState, out: &mut Output) {
    request.status = match state {
        RequestState::Withdrawn => EntryStatus::Interrupted,
        _ => EntryStatus::Completed,
    };
    if let EntryContent::Request(RequestContent { state: now, .. }) = &mut request.content {
        *now = state;
    }
    out.event(Event::Put(Box::new(request)));
}
