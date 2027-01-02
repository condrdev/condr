//! What the tests of an adapter keep of what it says, as the Chat would: each adapter's own
//! `tests` play its CLI. It holds the adapter to what every one of them owes the Server.

use super::adapter::{Event, Message, Part, Settings};
use super::conversation::Conversation;
use condr_core::chat::{
    ChatImage, ChatOffer, ChatProblem, ContextUse, Entry, EntryContent, EntryId, EntryStatus,
    Marker, MessageId, MessagePart, OptionMeaning, RequestAnswer, RequestContent, RequestKind,
    RequestOutcome, RequestState, RunningStep, TodoItem, TodoStatus, ToolDiff, Turn, TurnId,
    TurnOutcome, UserMessage, plain_text, summary_line,
};
use condr_core::group::said_in;

pub(super) struct Kept {
    pub conversation: Conversation,
    pub events: Vec<Event>,
    pub ready: bool,
    pub loaded: bool,
    pub background: Vec<RunningStep>,
    pub not_stopped: Vec<(EntryId, String)>,
    pub problem: Option<ChatProblem>,
    pub session: Option<String>,
    pub title: Option<String>,
    pub offer: ChatOffer,
    pub settings: Settings,
    pub context: Option<ContextUse>,
    pub todo: Vec<TodoItem>,
    pub suggestion: Vec<MessagePart>,
    pub undelivered: Vec<MessageId>,
    pub unread: Vec<MessageId>,
    /// Those sent into the Turn under way, and into Turns that are over.
    steered: Vec<MessageId>,
    taken: Vec<MessageId>,
    pub turn: Option<TurnId>,
}

impl Kept {
    pub(super) fn new() -> Self {
        Self {
            conversation: Conversation::new(1),
            events: Vec::new(),
            ready: false,
            loaded: false,
            background: Vec::new(),
            not_stopped: Vec::new(),
            problem: None,
            session: None,
            title: None,
            offer: ChatOffer::default(),
            settings: Settings::default(),
            context: None,
            todo: Vec::new(),
            suggestion: Vec::new(),
            undelivered: Vec::new(),
            unread: Vec::new(),
            steered: Vec::new(),
            taken: Vec::new(),
            turn: None,
        }
    }

    pub(super) fn keep(&mut self, event: Event) {
        self.events.push(event.clone());
        match event {
            Event::Ready => self.ready = true,
            Event::Loaded => {
                assert!(
                    !self.ready,
                    "what was said before comes before anything else"
                );
                self.loaded = true;
            }
            Event::Problem(problem) => self.problem = Some(problem),
            Event::Session(session) => self.session = Some(session),
            Event::Title(title) => self.title = Some(title),
            Event::Offer(offer) => self.offer = offer,
            Event::Settings(settings) => self.settings = settings,
            Event::Context(context) => self.context = Some(context),
            Event::Todo(items) => self.todo = items,
            Event::Suggestion(message) => self.suggestion = message,
            Event::TurnStarted { id, message, at } => {
                assert_eq!(self.turn, None, "one Turn at a time");
                self.turn = Some(id.clone());
                self.conversation.put_turn(Turn {
                    id: id.clone(),
                    message,
                    sender: None,
                    started_at: at,
                    ended_at: None,
                    outcome: TurnOutcome::Running,
                    detail: None,
                    cut_by_restart: false,
                });
                if let Some(message) = message {
                    self.conversation
                        .edit(&EntryId::new(message.to_string()), |entry| {
                            entry.turn = Some(id);
                        });
                }
            }
            Event::TurnEnded {
                id,
                outcome,
                detail,
                at,
                goes_on,
            } => {
                assert_eq!(self.turn.take(), Some(id.clone()));
                self.taken.append(&mut self.steered);
                self.conversation
                    .end_turn(&id, outcome, detail, at, &goes_on);
            }
            Event::Put(entry) => {
                let empty = matches!(&entry.content,
                    EntryContent::Thought { text } | EntryContent::Answer { text } if text.is_empty());
                assert!(!entry.summary.is_empty() && !empty, "{entry:?}");
                self.conversation.put(*entry);
            }
            Event::Append { id, text } => {
                assert!(self.conversation.entry(&id).is_some(), "{id} was never put");
                self.conversation.append(&id, &text);
            }
            Event::Undelivered(message) => {
                let gone = self.taken.contains(&message);
                assert!(!gone, "its Turn's end said that the Agent had it");
                self.undelivered.push(message);
            }
            Event::Image { .. } | Event::SentFor { .. } => {}
            Event::Unread(message) => {
                assert!(self.turn.is_some(), "it comes before the Turn's end");
                self.unread.push(message);
            }
            Event::Background(tasks) => self.background = tasks,
            Event::NotStopped { step, why } => self.not_stopped.push((step, why)),
        }
    }

    /// A message goes to the adapter.
    pub(super) fn send(&mut self, message: &Message, steer: bool) {
        let parts: Vec<MessagePart> = message
            .parts
            .iter()
            .enumerate()
            .map(|(index, part)| match part {
                Part::Text(text) => MessagePart::Text(text.clone()),
                Part::File { path, .. } => MessagePart::File(path.clone()),
                Part::Image { mime, base64 } => MessagePart::Image(ChatImage {
                    id: index.to_string(),
                    mime: mime.clone(),
                    name: None,
                    bytes: base64.len() as u64 / 4 * 3,
                }),
            })
            .collect();
        self.conversation.put(Entry {
            id: EntryId::new(message.id.to_string()),
            order: 0,
            turn: self.turn.clone().filter(|_| steer),
            parent: None,
            at: None,
            ended_at: None,
            status: EntryStatus::Completed,
            summary: summary_line(&said_in(&plain_text(&parts))),
            cut: None,
            content: EntryContent::User(UserMessage {
                id: Some(message.id),
                sender: None,
                parts,
                steered: steer,
                unconfirmed: false,
            }),
        });
        self.steered.extend(steer.then_some(message.id));
    }

    pub(super) fn waiting(&self) -> Option<&Entry> {
        self.conversation
            .entries()
            .find(|entry| entry.request().is_some_and(RequestContent::is_waiting))
    }

    /// The Request `id` is answered, which closes its Entry.
    pub(super) fn answer(&mut self, id: &EntryId, answer: &RequestAnswer) {
        self.conversation.edit(id, |entry| {
            entry.status = EntryStatus::Completed;
            let EntryContent::Request(request) = &mut entry.content else {
                unreachable!();
            };
            let outcome = match answer {
                RequestAnswer::Allow => RequestOutcome::Allowed,
                RequestAnswer::Deny { .. } => RequestOutcome::Denied,
                RequestAnswer::Answers(_) => RequestOutcome::Answered,
                RequestAnswer::Option { id, .. } => {
                    let options = &request.options;
                    let chosen = options.iter().find(|option| option.id == *id).unwrap();
                    match chosen.meaning {
                        OptionMeaning::AllowAlways => RequestOutcome::AlwaysAllowed,
                        meaning if meaning.allows() => RequestOutcome::Allowed,
                        _ => RequestOutcome::Denied,
                    }
                }
            };
            request.state = RequestState::Answered {
                outcome,
                by: None,
                text: String::new(),
            };
        });
    }

    /// The conversation in lines a person can check: a Turn and how it went, then what is in
    /// it, what a subagent did further in.
    pub(super) fn shown(&self) -> String {
        let mut shown = String::new();
        let mut turn = None;
        for entry in self.conversation.entries() {
            if entry.turn != turn || turn.is_none() {
                turn.clone_from(&entry.turn);
                let of = turn.as_ref().and_then(|id| self.conversation.turn(id));
                shown += &match of {
                    Some(turn) => show_turn(turn),
                    None => "-- outside any Turn\n".to_owned(),
                };
            }
            if entry.parent.is_some() {
                shown += "    ";
            }
            shown += &format!("{}\n", show(entry));
        }
        shown
    }
}

pub(super) fn show_turn(turn: &Turn) -> String {
    let by = match turn.message {
        Some(_) => "",
        None => " by itself",
    };
    let detail = turn.detail.as_ref().map(|detail| format!(": {detail}"));
    let detail = detail.unwrap_or_default();
    format!("-- {:?}{by}{detail}\n", turn.outcome)
}

pub(super) fn line(text: &str) -> String {
    text.trim_end().replace('\n', "/")
}

pub(super) fn show(entry: &Entry) -> String {
    let text = match &entry.content {
        EntryContent::User(user) => {
            let how = if user.steered { "steers" } else { "says" };
            let parts: Vec<String> = user
                .parts
                .iter()
                .map(|part| match part {
                    MessagePart::Text(text) => line(text),
                    MessagePart::Image(image) => format!("[{} {}]", image.mime, image.bytes),
                    MessagePart::File(path) => format!("[{path}]"),
                    MessagePart::Reference { path, .. } => format!("[{path}]"),
                })
                .collect();
            return format!("user {how}: {}", parts.join(" "));
        }
        EntryContent::Answer { text } => format!("answer: {}", line(text)),
        EntryContent::Thought { text } => format!("thought: {}", line(text)),
        EntryContent::Tool(tool) => {
            let mut said = format!("{:?} {}: {}", tool.category, tool.name, tool.title);
            for diff in &tool.diffs {
                said += &show_diff(diff);
            }
            if !tool.output.is_empty() {
                said += &format!(" -> {}", line(&tool.output));
            }
            for image in &tool.images {
                said += &format!(" [{} {}]", image.mime, image.bytes);
            }
            if let Some(code) = tool.exit_code {
                said += &format!(" ({code})");
            }
            said
        }
        EntryContent::Todo(items) => {
            let items: Vec<String> = items
                .iter()
                .map(|item| {
                    let mark = match item.status {
                        TodoStatus::Pending => ' ',
                        TodoStatus::Running => '>',
                        TodoStatus::Completed => 'x',
                    };
                    format!("[{mark}] {}", item.text)
                })
                .collect();
            format!("to do: {}", items.join(" "))
        }
        EntryContent::Marker(Marker { kind, text, .. }) => {
            format!("marker {kind:?}: {}", line(text))
        }
        EntryContent::Request(request) => show_request(request),
        EntryContent::Unknown { kind } => format!("unknown {kind}"),
    };
    match entry.status {
        EntryStatus::Completed => text,
        status => format!("{text} ({status:?})"),
    }
}

fn show_diff(diff: &ToolDiff) -> String {
    let from = diff.old_path.as_ref().map(|old| format!("{old} -> "));
    format!(
        " {{{:?} {}{} +{} -{}}}",
        diff.status,
        from.unwrap_or_default(),
        diff.path,
        diff.stat.added,
        diff.stat.deleted
    )
}

fn show_request(request: &RequestContent) -> String {
    let state = match &request.state {
        RequestState::Waiting => "waits".to_owned(),
        RequestState::Withdrawn => "withdrawn".to_owned(),
        RequestState::Unsupported => "unsupported".to_owned(),
        RequestState::Answered { outcome, text, .. } if text.is_empty() => format!("{outcome:?}"),
        RequestState::Answered { outcome, text, .. } => format!("{outcome:?} {text}"),
    };
    let asks = match &request.kind {
        RequestKind::Permission {
            category,
            tool,
            title,
            reason,
            diffs,
            ..
        } => {
            let diffs: String = diffs.iter().map(show_diff).collect();
            let reason = reason.as_ref().map(|reason| format!(", \"{reason}\""));
            let reason = reason.unwrap_or_default();
            format!("may {category:?} {tool}: {title}{diffs}{reason}")
        }
        RequestKind::Question { questions, .. } => {
            let questions: Vec<String> = questions
                .iter()
                .map(|question| {
                    let options: Vec<&str> = question
                        .options
                        .iter()
                        .map(|option| option.label.as_str())
                        .collect();
                    let own = if question.own_words { ", or" } else { "" };
                    let secret = if question.secret { " (secret)" } else { "" };
                    format!("{} [{}{own}]{secret}", question.text, options.join(", "))
                })
                .collect();
            format!("asks {}", questions.join(" "))
        }
        RequestKind::PlanReview { plan } => format!("plans {}", line(plan)),
        RequestKind::Unknown => "asks something unknown".to_owned(),
    };
    format!("{asks} = {state}")
}
