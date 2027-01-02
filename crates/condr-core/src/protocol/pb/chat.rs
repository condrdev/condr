//! Chats on the wire, `ChatService`'s messages (ADR 0115).

use super::session::{
    agent_kind, change_status, command_agent_kind, decode_change_status, decode_hunk, encode_hunk,
    optional_command_agent, split_direction,
};
use super::*;
use crate::chat::{
    AllowRule, ChatAbilities, ChatChoice, ChatCommand, ChatHistory, ChatImage, ChatModel,
    ChatOffer, ChatPhase, ChatPosition, ChatProblem, ChatProblemKind, ChatQueue, ChatState,
    ChatUpdate, ContextUse, Entry, EntryChange, EntryContent, EntryId, EntryStatus, Marker,
    MarkerKind, MessageId, MessagePart, OptionMeaning, Origin, PauseReason, Question,
    QuestionFormat, QuestionOption, QueuedMessage, RequestAnswer, RequestContent, RequestKind,
    RequestOption, RequestOutcome, RequestState, RuleReach, RunningStep, Sender, SenderKind,
    TodoItem, TodoStatus, ToolCall, ToolCategory, ToolDiff, Turn, TurnId, TurnOutcome, UserMessage,
    valid_image_id,
};
use crate::protocol::calls::{self as domain, CallPayload, Caller, ChatPlace};
use crate::{GitDiffStat, PaneId, TabId, WorkspaceId};
use prost::Message as _;

/// The most of anything a Chat's message repeats; prost has materialized them already, and
/// the frame limit bounds that.
const MAX_ITEMS: usize = 100_000;

/// An enum whose variants have the same names on both sides, and what an unknown value
/// reads as.
macro_rules! wire_enum {
    ($encode:ident, $decode:ident, $domain:ty, $wire:ident, else $fallback:ident,
     $($variant:ident),+ $(,)?) => {
        pub(super) fn $encode(value: $domain) -> i32 {
            (match value {
                $(<$domain>::$variant => super::$wire::$variant,)+
            }) as i32
        }

        pub(super) fn $decode(raw: i32) -> WireResult<$domain> {
            Ok(match enum_or(raw, stringify!($wire), super::$wire::$fallback)? {
                super::$wire::Unspecified => unreachable!("enum_or rejects 0"),
                $(super::$wire::$variant => <$domain>::$variant,)+
            })
        }
    };
}

wire_enum!(encode_origin, decode_origin, Origin, ChatOrigin, else Unknown,
    Desktop, Phone, Cli, Server, Unknown);
wire_enum!(encode_sender_kind, decode_sender_kind, SenderKind, ChatSenderKind, else Unknown,
    User, Agent, TeamMember, Condr, Unknown);
wire_enum!(encode_outcome, decode_outcome, TurnOutcome, ChatTurnOutcome, else Unknown,
    Running, Completed, Interrupted, Failed, Lost, Unknown);
wire_enum!(encode_status, decode_status, EntryStatus, ChatEntryStatus, else Unknown,
    Running, Completed, Failed, Interrupted, Unknown);
wire_enum!(encode_category, decode_category, ToolCategory, ChatToolCategory, else Other,
    Read, Edit, Run, Search, Fetch, Subagent, Other);
wire_enum!(encode_todo_status, decode_todo_status, TodoStatus, ChatTodoStatus, else Pending,
    Pending, Running, Completed);
wire_enum!(encode_marker_kind, decode_marker_kind, MarkerKind, ChatMarkerKind, else Notice,
    Compacted, Interrupted, Failed, ModelChanged, ProcessLost, Notice, ModeChanged,
    EffortChanged, FolderTrusted, SpeedChanged, UltracodeChanged, FastUnavailable,
    StepStopped);
wire_enum!(encode_format, decode_format, QuestionFormat, ChatQuestionFormat, else Text,
    Text, Number, Integer);
wire_enum!(encode_meaning, decode_meaning, OptionMeaning, ChatOptionMeaning, else Other,
    AllowOnce, AllowAlways, AllowWithEdits, DenyOnce, DenyAlways, Other);
wire_enum!(encode_reach, decode_reach, RuleReach, ChatRuleReach, else Everywhere,
    Conversation, Folder, SharedFolder, Everywhere);
wire_enum!(encode_answered, decode_answered, RequestOutcome, ChatRequestOutcome, else Answered,
    Allowed, AlwaysAllowed, Denied, Answered);
wire_enum!(encode_pause, decode_pause, PauseReason, ChatPauseReason, else Interrupted,
    Interrupted, TurnFailed, ProcessLost, ServerRestarted);
wire_enum!(encode_problem_kind, decode_problem_kind, ChatProblemKind, ChatProblemKind,
    else StartFailed,
    FolderNotTrusted, NotInstalled, NotSignedIn, TooOld, StartFailed, HeldElsewhere,
    ConversationGone, HandoverFailed);
wire_enum!(encode_handover_step, decode_handover_step, domain::HandoverProgress, HandoverStep,
    else Starting,
    Ending, Waiting, Starting, Done);

pub(super) fn message_id(bytes: Vec<u8>) -> WireResult<MessageId> {
    <[u8; 16]>::try_from(bytes.as_slice())
        .map(MessageId::from_bytes)
        .map_err(|_| malformed("a message id is not 16 bytes"))
}

/// Every one of `items`, but those a newer peer added a kind for.
fn known<T, U>(
    items: Vec<T>,
    what: &str,
    decode: impl Fn(T) -> WireResult<U>,
) -> WireResult<Vec<U>> {
    bounded(items.len(), MAX_ITEMS, what)?;
    let mut decoded = Vec::with_capacity(items.len());
    for item in items {
        match decode(item) {
            Ok(item) => decoded.push(item),
            Err(WireError::Unknown) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(decoded)
}

/// Every one of `items`, or the whole message is unknown.
pub(super) fn every<T, U>(
    items: Vec<T>,
    what: &str,
    decode: impl Fn(T) -> WireResult<U>,
) -> WireResult<Vec<U>> {
    bounded(items.len(), MAX_ITEMS, what)?;
    items.into_iter().map(decode).collect()
}

pub(super) fn encode_sender(sender: &Sender) -> ChatSender {
    ChatSender {
        kind: encode_sender_kind(sender.kind),
        name: sender.name.clone(),
        origin: encode_origin(sender.origin),
    }
}

pub(super) fn decode_sender(sender: ChatSender) -> WireResult<Sender> {
    Ok(Sender {
        kind: decode_sender_kind(sender.kind)?,
        name: sender.name,
        origin: decode_origin(sender.origin)?,
    })
}

fn encode_image(image: &ChatImage) -> super::ChatImage {
    super::ChatImage {
        id: image.id.clone(),
        mime: image.mime.clone(),
        name: image.name.clone(),
        bytes: image.bytes,
    }
}

fn decode_image(image: super::ChatImage) -> WireResult<ChatImage> {
    if !valid_image_id(&image.id) {
        return Err(malformed("an image id is not one a Chat gives"));
    }
    Ok(ChatImage {
        id: image.id,
        mime: image.mime,
        name: image.name,
        bytes: image.bytes,
    })
}

pub(super) fn encode_part(part: &MessagePart) -> ChatMessagePart {
    use chat_message_part::Part;
    ChatMessagePart {
        part: Some(match part {
            MessagePart::Text(text) => Part::Text(text.clone()),
            MessagePart::Reference { path, folder } => Part::Reference(ChatReference {
                path: path.to_string(),
                folder: *folder,
            }),
            MessagePart::File(path) => Part::File(path.clone()),
            MessagePart::Image(image) => Part::Image(encode_image(image)),
        }),
    }
}

pub(super) fn decode_part(part: ChatMessagePart) -> WireResult<MessagePart> {
    use chat_message_part::Part;
    Ok(match member(part.part)? {
        Part::Text(text) => MessagePart::Text(text),
        Part::Reference(reference) => MessagePart::Reference {
            path: relative_path(reference.path)?,
            folder: reference.folder,
        },
        Part::File(path) => MessagePart::File(path),
        Part::Image(image) => MessagePart::Image(decode_image(image)?),
    })
}

/// A message's parts as the Server's store keeps them, whole.
pub fn encode_chat_message(parts: &[MessagePart]) -> Vec<u8> {
    super::ChatDraft {
        parts: parts.iter().map(encode_part).collect(),
    }
    .encode_to_vec()
}

pub fn decode_chat_message(bytes: &[u8]) -> Result<Vec<MessagePart>, String> {
    let draft = super::ChatDraft::decode(bytes).map_err(|error| error.to_string())?;
    every(draft.parts, "message parts", decode_part).map_err(|error| error.to_string())
}

/// A sender as the Server's store keeps it.
pub fn encode_chat_sender(sender: &Sender) -> Vec<u8> {
    encode_sender(sender).encode_to_vec()
}

pub fn decode_chat_sender(bytes: &[u8]) -> Result<Sender, String> {
    let sender = ChatSender::decode(bytes).map_err(|error| error.to_string())?;
    decode_sender(sender).map_err(|error| error.to_string())
}

fn encode_tool_diff(diff: &ToolDiff) -> ChatToolDiff {
    ChatToolDiff {
        path: diff.path.clone(),
        old_path: diff.old_path.clone(),
        status: change_status(diff.status) as i32,
        added: diff.stat.added,
        deleted: diff.stat.deleted,
        hunks: diff.hunks.iter().map(encode_hunk).collect(),
    }
}

fn decode_tool_diff(diff: ChatToolDiff) -> WireResult<ToolDiff> {
    Ok(ToolDiff {
        path: diff.path,
        old_path: diff.old_path,
        status: decode_change_status(diff.status)?,
        stat: GitDiffStat {
            added: diff.added,
            deleted: diff.deleted,
        },
        hunks: every(diff.hunks, "hunks", decode_hunk)?,
    })
}

fn encode_todo_item(item: &TodoItem) -> ChatTodoItem {
    ChatTodoItem {
        text: item.text.clone(),
        status: encode_todo_status(item.status),
    }
}

fn decode_todo_item(item: ChatTodoItem) -> WireResult<TodoItem> {
    Ok(TodoItem {
        text: item.text,
        status: decode_todo_status(item.status)?,
    })
}

fn encode_request(request: &RequestContent) -> ChatRequestContent {
    use chat_request_content::{Kind, State};
    ChatRequestContent {
        kind: match &request.kind {
            RequestKind::Permission {
                category,
                tool,
                title,
                reason,
                input,
                diffs,
                call,
            } => Some(Kind::Permission(ChatPermission {
                category: encode_category(*category),
                tool: tool.clone(),
                title: title.clone(),
                reason: reason.clone(),
                input: input.clone(),
                diffs: diffs.iter().map(encode_tool_diff).collect(),
                call: call.as_ref().map(ToString::to_string),
            })),
            RequestKind::Question { message, questions } => Some(Kind::Question(ChatQuestions {
                message: message.clone(),
                questions: questions.iter().map(encode_question).collect(),
            })),
            RequestKind::PlanReview { plan } => Some(Kind::PlanReview(plan.clone())),
            // Unset, as it arrived.
            RequestKind::Unknown => None,
        },
        options: request
            .options
            .iter()
            .map(|option| ChatRequestOption {
                id: option.id.clone(),
                meaning: encode_meaning(option.meaning),
                label: option.label.clone(),
                rule: option.rule.as_ref().map(|rule| ChatAllowRule {
                    text: rule.text.clone(),
                    reach: encode_reach(rule.reach),
                    in_terminal: rule.in_terminal,
                }),
            })
            .collect(),
        blocking: request.blocking,
        state: Some(match &request.state {
            RequestState::Waiting => State::Waiting(super::Empty {}),
            RequestState::Answered { outcome, by, text } => State::Answered(ChatRequestAnswered {
                outcome: encode_answered(*outcome),
                by: by.as_ref().map(encode_sender),
                text: text.clone(),
            }),
            RequestState::Withdrawn => State::Withdrawn(super::Empty {}),
            RequestState::Unsupported => State::Unsupported(super::Empty {}),
        }),
    }
}

fn decode_request(request: ChatRequestContent) -> WireResult<RequestContent> {
    use chat_request_content::{Kind, State};
    Ok(RequestContent {
        kind: match request.kind {
            Some(Kind::Permission(permission)) => RequestKind::Permission {
                category: decode_category(permission.category)?,
                tool: permission.tool,
                title: permission.title,
                reason: permission.reason,
                input: permission.input,
                diffs: every(permission.diffs, "diffs", decode_tool_diff)?,
                call: permission.call.map(EntryId::new),
            },
            Some(Kind::Question(questions)) => RequestKind::Question {
                message: questions.message,
                questions: every(questions.questions, "questions", decode_question)?,
            },
            Some(Kind::PlanReview(plan)) => RequestKind::PlanReview { plan },
            None => RequestKind::Unknown,
        },
        options: every(request.options, "options", |option| {
            Ok(RequestOption {
                id: option.id,
                meaning: decode_meaning(option.meaning)?,
                label: option.label,
                rule: option
                    .rule
                    .map(|rule| {
                        Ok(AllowRule {
                            text: rule.text,
                            reach: decode_reach(rule.reach)?,
                            in_terminal: rule.in_terminal,
                        })
                    })
                    .transpose()?,
            })
        })?,
        blocking: request.blocking,
        state: match request.state {
            Some(State::Waiting(_)) => RequestState::Waiting,
            Some(State::Answered(answered)) => RequestState::Answered {
                outcome: decode_answered(answered.outcome)?,
                by: answered.by.map(decode_sender).transpose()?,
                text: answered.text,
            },
            Some(State::Withdrawn(_)) | None => RequestState::Withdrawn,
            Some(State::Unsupported(_)) => RequestState::Unsupported,
        },
    })
}

/// A Request's wire form, which `GetChatRequest` sends in parts.
pub fn encode_chat_request(request: &RequestContent) -> Vec<u8> {
    encode_request(request).encode_to_vec()
}

/// The Request whose [`encode_chat_request`] bytes these are.
pub fn decode_chat_request(bytes: &[u8]) -> Result<RequestContent, String> {
    let request = ChatRequestContent::decode(bytes).map_err(|error| error.to_string())?;
    decode_request(request).map_err(|error| error.to_string())
}

fn encode_question(question: &Question) -> ChatQuestion {
    ChatQuestion {
        id: question.id.clone(),
        header: question.header.clone(),
        text: question.text.clone(),
        options: question
            .options
            .iter()
            .map(|option| ChatQuestionOption {
                id: option.id.clone(),
                label: option.label.clone(),
                description: option.description.clone(),
                preview: option.preview.clone(),
            })
            .collect(),
        multiple: question.multiple,
        own_words: question.own_words,
        format: encode_format(question.format),
        secret: question.secret,
        required: question.required,
    }
}

fn decode_question(question: ChatQuestion) -> WireResult<Question> {
    Ok(Question {
        id: question.id,
        header: question.header,
        text: question.text,
        options: every(question.options, "answers", |option| {
            Ok(QuestionOption {
                id: option.id,
                label: option.label,
                description: option.description,
                preview: option.preview,
            })
        })?,
        multiple: question.multiple,
        own_words: question.own_words,
        format: decode_format(question.format)?,
        secret: question.secret,
        required: question.required,
    })
}

fn encode_entry(entry: &Entry) -> ChatEntry {
    use chat_entry::Content;
    ChatEntry {
        id: entry.id.to_string(),
        order: entry.order,
        turn: entry.turn.as_ref().map(ToString::to_string),
        parent: entry.parent.as_ref().map(ToString::to_string),
        at: entry.at,
        ended_at: entry.ended_at,
        status: encode_status(entry.status),
        summary: entry.summary.clone(),
        cut: entry.cut,
        content: Some(match &entry.content {
            EntryContent::User(user) => Content::User(ChatUserMessage {
                id: user.id.map(|id| id.as_bytes().to_vec()),
                sender: user.sender.as_ref().map(encode_sender),
                parts: user.parts.iter().map(encode_part).collect(),
                steered: user.steered,
                unconfirmed: user.unconfirmed,
            }),
            EntryContent::Answer { text } => Content::Answer(text.clone()),
            EntryContent::Thought { text } => Content::Thought(text.clone()),
            EntryContent::Tool(tool) => Content::Tool(ChatToolCall {
                category: encode_category(tool.category),
                name: tool.name.clone(),
                title: tool.title.clone(),
                input: tool.input.clone(),
                output: tool.output.clone(),
                diffs: tool.diffs.iter().map(encode_tool_diff).collect(),
                images: tool.images.iter().map(encode_image).collect(),
                exit_code: tool.exit_code,
            }),
            EntryContent::Todo(items) => Content::Todo(ChatTodo {
                items: items.iter().map(encode_todo_item).collect(),
            }),
            EntryContent::Request(request) => Content::Request(encode_request(request)),
            EntryContent::Marker(marker) => Content::Marker(ChatMarker {
                kind: encode_marker_kind(marker.kind),
                text: marker.text.clone(),
                by: marker.by.as_ref().map(encode_sender),
            }),
            EntryContent::Unknown { kind } => Content::Unknown(kind.clone()),
        }),
    }
}

/// An Entry of a kind a newer Server added keeps its shell as an unknown one.
fn decode_entry(entry: ChatEntry) -> WireResult<Entry> {
    use chat_entry::Content;
    Ok(Entry {
        id: EntryId::new(entry.id),
        order: entry.order,
        turn: entry.turn.map(TurnId::new),
        parent: entry.parent.map(EntryId::new),
        at: entry.at,
        ended_at: entry.ended_at,
        status: decode_status(entry.status)?,
        summary: entry.summary,
        cut: entry.cut,
        content: match entry.content {
            Some(Content::User(user)) => EntryContent::User(UserMessage {
                id: user.id.map(message_id).transpose()?,
                sender: user.sender.map(decode_sender).transpose()?,
                parts: known(user.parts, "message parts", decode_part)?,
                steered: user.steered,
                unconfirmed: user.unconfirmed,
            }),
            Some(Content::Answer(text)) => EntryContent::Answer { text },
            Some(Content::Thought(text)) => EntryContent::Thought { text },
            Some(Content::Tool(tool)) => EntryContent::Tool(ToolCall {
                category: decode_category(tool.category)?,
                name: tool.name,
                title: tool.title,
                input: tool.input,
                output: tool.output,
                diffs: every(tool.diffs, "diffs", decode_tool_diff)?,
                images: every(tool.images, "images", decode_image)?,
                exit_code: tool.exit_code,
            }),
            Some(Content::Todo(todo)) => {
                EntryContent::Todo(every(todo.items, "to-dos", decode_todo_item)?)
            }
            Some(Content::Request(request)) => EntryContent::Request(decode_request(request)?),
            Some(Content::Marker(marker)) => EntryContent::Marker(Marker {
                kind: decode_marker_kind(marker.kind)?,
                text: marker.text,
                by: marker.by.map(decode_sender).transpose()?,
            }),
            Some(Content::Unknown(kind)) => EntryContent::Unknown { kind },
            None => EntryContent::Unknown {
                kind: String::new(),
            },
        },
    })
}

fn encode_turn(turn: &Turn) -> ChatTurn {
    ChatTurn {
        id: turn.id.to_string(),
        message: turn.message.map(|id| id.as_bytes().to_vec()),
        sender: turn.sender.as_ref().map(encode_sender),
        started_at: turn.started_at,
        ended_at: turn.ended_at,
        outcome: encode_outcome(turn.outcome),
        detail: turn.detail.clone(),
        cut_by_restart: turn.cut_by_restart,
    }
}

fn decode_turn(turn: ChatTurn) -> WireResult<Turn> {
    Ok(Turn {
        id: TurnId::new(turn.id),
        message: turn.message.map(message_id).transpose()?,
        sender: turn.sender.map(decode_sender).transpose()?,
        started_at: turn.started_at,
        ended_at: turn.ended_at,
        outcome: decode_outcome(turn.outcome)?,
        detail: turn.detail,
        cut_by_restart: turn.cut_by_restart,
    })
}

fn encode_state(state: &ChatState) -> super::ChatState {
    use super::{ChatHistory as History, ChatPhase as Phase};
    let (phase, problem) = match &state.phase {
        ChatPhase::Stopped => (Phase::Stopped, None),
        ChatPhase::Starting => (Phase::Starting, None),
        ChatPhase::Ready => (Phase::Ready, None),
        ChatPhase::Problem(problem) => (
            Phase::Problem,
            Some(super::ChatProblem {
                kind: encode_problem_kind(problem.kind),
                message: problem.message.clone(),
                needed: problem.needed.clone(),
                found: problem.found.clone(),
                pane_id: problem.pane.map(PaneId::as_u64),
            }),
        ),
    };
    let (history, history_error) = match &state.history {
        ChatHistory::Loading => (History::Loading, String::new()),
        ChatHistory::Whole => (History::Whole, String::new()),
        ChatHistory::Dropped => (History::Dropped, String::new()),
        ChatHistory::Unreadable(error) => (History::Unreadable, error.clone()),
    };
    super::ChatState {
        phase: phase as i32,
        problem,
        empty: state.empty,
        history: history as i32,
        history_error,
        turn: state.turn.as_ref().map(ToString::to_string),
        requests: state.requests.iter().map(ToString::to_string).collect(),
        mode: state.mode.clone(),
        model: state.model.clone(),
        effort: state.effort.clone(),
        speed: state.speed.clone(),
        ultracode: state.ultracode,
        context: state.context.map(|context| ChatContext {
            used: context.used,
            total: context.total,
        }),
        todo: state.todo.iter().map(encode_todo_item).collect(),
        subagents: encode_running(&state.subagents),
        background: encode_running(&state.background),
        working: state.working,
        suggestion: state.suggestion.iter().map(encode_part).collect(),
    }
}

fn decode_state(state: super::ChatState) -> WireResult<ChatState> {
    use super::{ChatHistory as History, ChatPhase as Phase};
    Ok(ChatState {
        phase: match enum_or(state.phase, "Chat phase", Phase::Stopped)? {
            Phase::Unspecified => unreachable!("enum_or rejects 0"),
            Phase::Stopped => ChatPhase::Stopped,
            Phase::Starting => ChatPhase::Starting,
            Phase::Ready => ChatPhase::Ready,
            Phase::Problem => {
                let problem = required(state.problem, "problem")?;
                ChatPhase::Problem(ChatProblem {
                    kind: decode_problem_kind(problem.kind)?,
                    message: problem.message,
                    needed: problem.needed,
                    found: problem.found,
                    pane: problem.pane_id.map(PaneId::from_u64),
                })
            }
        },
        empty: state.empty,
        history: match enum_or(state.history, "Chat history", History::Whole)? {
            History::Unspecified => unreachable!("enum_or rejects 0"),
            History::Loading => ChatHistory::Loading,
            History::Whole => ChatHistory::Whole,
            History::Dropped => ChatHistory::Dropped,
            History::Unreadable => ChatHistory::Unreadable(state.history_error),
        },
        turn: state.turn.map(TurnId::new),
        requests: state.requests.into_iter().map(EntryId::new).collect(),
        mode: state.mode,
        model: state.model,
        effort: state.effort,
        speed: state.speed,
        ultracode: state.ultracode,
        context: state.context.map(|context| ContextUse {
            used: context.used,
            total: context.total,
        }),
        todo: every(state.todo, "to-dos", decode_todo_item)?,
        subagents: decode_running(state.subagents)?,
        background: decode_running(state.background)?,
        working: state.working,
        // One with a part this build does not know would ask for something else without it.
        suggestion: (state.suggestion.into_iter().map(decode_part))
            .collect::<WireResult<_>>()
            .unwrap_or_default(),
    })
}

pub(super) fn encode_running(steps: &[RunningStep]) -> Vec<ChatRunningStep> {
    let steps = steps.iter().map(|step| ChatRunningStep {
        entry: step.entry.to_string(),
        title: step.title.clone(),
        stopping: step.stopping,
    });
    steps.collect()
}

pub(super) fn decode_running(steps: Vec<ChatRunningStep>) -> WireResult<Vec<RunningStep>> {
    every(steps, "steps at work", |step| {
        Ok(RunningStep {
            entry: EntryId::new(step.entry),
            title: step.title,
            stopping: step.stopping,
        })
    })
}

fn encode_queue(queue: &ChatQueue) -> super::ChatQueue {
    super::ChatQueue {
        messages: queue
            .messages
            .iter()
            .map(|message| ChatQueuedMessage {
                id: message.id.as_bytes().to_vec(),
                sender: Some(encode_sender(&message.sender)),
                parts: message.parts.iter().map(encode_part).collect(),
                cut: message.cut,
                queued_at: message.queued_at,
                command: message.command,
                replaces: message.replaces.as_ref().map(ToString::to_string),
            })
            .collect(),
        paused: encode_paused(queue.paused),
    }
}

pub(super) fn encode_paused(paused: Option<PauseReason>) -> i32 {
    paused.map_or(0, encode_pause)
}

pub(super) fn decode_paused(raw: i32) -> WireResult<Option<PauseReason>> {
    match raw {
        0 => Ok(None),
        raw => decode_pause(raw).map(Some),
    }
}

fn decode_queue(queue: super::ChatQueue) -> WireResult<ChatQueue> {
    Ok(ChatQueue {
        messages: every(queue.messages, "queued messages", |message| {
            Ok(QueuedMessage {
                id: message_id(message.id)?,
                sender: decode_sender(required(message.sender, "sender")?)?,
                parts: known(message.parts, "message parts", decode_part)?,
                cut: message.cut,
                queued_at: message.queued_at,
                command: message.command,
                replaces: message.replaces.map(EntryId::new),
            })
        })?,
        paused: decode_paused(queue.paused)?,
    })
}

fn encode_choice(choice: &ChatChoice) -> super::ChatChoice {
    super::ChatChoice {
        id: choice.id.clone(),
        label: choice.label.clone(),
        description: choice.description.clone(),
    }
}

fn decode_choice(choice: super::ChatChoice) -> WireResult<ChatChoice> {
    Ok(ChatChoice {
        id: choice.id,
        label: choice.label,
        description: choice.description,
    })
}

fn encode_offer(offer: &ChatOffer) -> super::ChatOffer {
    super::ChatOffer {
        steer: offer.abilities.steer,
        compact: offer.abilities.compact,
        hand_over: offer.abilities.hand_over,
        edit: offer.abilities.edit,
        edit_compacted: offer.abilities.edit_compacted,
        fork: offer.abilities.fork,
        ultracode: offer.abilities.ultracode,
        stop_steps: offer.abilities.stop_steps,
        modes: offer.modes.iter().map(encode_choice).collect(),
        models: offer
            .models
            .iter()
            .map(|model| super::ChatModel {
                id: model.id.clone(),
                label: model.label.clone(),
                description: model.description.clone(),
                efforts: model.efforts.iter().map(encode_choice).collect(),
                speeds: model.speeds.iter().map(encode_choice).collect(),
                takes_images: model.takes_images,
            })
            .collect(),
        commands: offer
            .commands
            .iter()
            .map(|command| super::ChatCommand {
                name: command.name.clone(),
                description: command.description.clone(),
                hint: command.hint.clone(),
            })
            .collect(),
    }
}

fn decode_offer(offer: super::ChatOffer) -> WireResult<ChatOffer> {
    Ok(ChatOffer {
        abilities: ChatAbilities {
            steer: offer.steer,
            compact: offer.compact,
            hand_over: offer.hand_over,
            edit: offer.edit,
            edit_compacted: offer.edit_compacted,
            fork: offer.fork,
            ultracode: offer.ultracode,
            stop_steps: offer.stop_steps,
        },
        modes: every(offer.modes, "modes", decode_choice)?,
        models: every(offer.models, "models", |model| {
            Ok(ChatModel {
                id: model.id,
                label: model.label,
                description: model.description,
                efforts: every(model.efforts, "efforts", decode_choice)?,
                speeds: every(model.speeds, "speeds", decode_choice)?,
                takes_images: model.takes_images,
            })
        })?,
        commands: every(offer.commands, "commands", |command| {
            Ok(ChatCommand {
                name: command.name,
                description: command.description,
                hint: command.hint,
            })
        })?,
    })
}

fn encode_position(position: ChatPosition) -> super::ChatPosition {
    super::ChatPosition {
        epoch: position.epoch,
        revision: position.revision,
    }
}

fn decode_position(position: super::ChatPosition) -> ChatPosition {
    ChatPosition {
        epoch: position.epoch,
        revision: position.revision,
    }
}

fn encode_entries(entries: &[Entry]) -> Vec<ChatEntry> {
    entries.iter().map(encode_entry).collect()
}

fn decode_entries(entries: Vec<ChatEntry>) -> WireResult<Vec<Entry>> {
    every(entries, "Entries", decode_entry)
}

pub(super) fn caller(pane: Option<u64>, origin: i32) -> WireResult<Caller> {
    Ok(Caller {
        pane: pane.map(PaneId::from_u64),
        origin: decode_origin(origin)?,
    })
}

payload!(ChatUpdate => super::ChatUpdate,
    |update| super::ChatUpdate {
        position: Some(encode_position(update.position)),
        replace: update.replace,
        caught_up: update.caught_up,
        state: update.state.as_deref().map(encode_state),
        queue: update.queue.as_ref().map(encode_queue),
        offer: update.offer.as_deref().map(encode_offer),
        turns: update.turns.iter().map(encode_turn).collect(),
        changes: update
            .changes
            .iter()
            .map(|change| {
                use chat_entry_change::Change;
                ChatEntryChange {
                    change: Some(match change {
                        EntryChange::Put(entry) => Change::Put(encode_entry(entry)),
                        EntryChange::Append { id, at, text } => Change::Append(ChatAppend {
                            id: id.to_string(),
                            at: *at,
                            text: text.clone(),
                        }),
                    }),
                }
            })
            .collect(),
        earlier: update.earlier,
    },
    |update| Self {
        position: decode_position(required(update.position, "position")?),
        replace: update.replace,
        caught_up: update.caught_up,
        state: update.state.map(decode_state).transpose()?.map(Box::new),
        queue: update.queue.map(decode_queue).transpose()?,
        offer: update.offer.map(decode_offer).transpose()?.map(Box::new),
        turns: every(update.turns, "Turns", decode_turn)?,
        changes: every(update.changes, "changes", |change| {
            use chat_entry_change::Change;
            Ok(match member(change.change)? {
                Change::Put(entry) => EntryChange::Put(Box::new(decode_entry(entry)?)),
                Change::Append(append) => EntryChange::Append {
                    id: EntryId::new(append.id),
                    at: append.at,
                    text: append.text,
                },
            })
        })?,
        earlier: update.earlier,
    },
);

payload!(domain::ChatActor => ChatActor,
    |actor| ChatActor {
        pane_id: actor.pane.as_u64(),
        caller: actor.by.pane.map(PaneId::as_u64),
        origin: encode_origin(actor.by.origin),
    },
    |actor| Self {
        pane: pane(actor.pane_id),
        by: caller(actor.caller, actor.origin)?,
    },
);

payload!(domain::ChatStepRef => ChatStepRef,
    |step| ChatStepRef {
        pane_id: step.pane.as_u64(),
        entry: step.entry.to_string(),
        caller: step.by.pane.map(PaneId::as_u64),
        origin: encode_origin(step.by.origin),
    },
    |step| Self {
        pane: pane(step.pane_id),
        entry: EntryId::new(step.entry),
        by: caller(step.caller, step.origin)?,
    },
);

payload!(domain::ChatOpen => ChatOpen,
    |open| {
        use chat_open::Place;
        ChatOpen {
            place: Some(match open.place {
                ChatPlace::NewTab(workspace) => Place::WorkspaceId(workspace.as_u64()),
                ChatPlace::Beside { pane, direction } => Place::Beside(ChatBeside {
                    pane_id: pane.as_u64(),
                    direction: SplitDirection::from(direction) as i32,
                }),
                ChatPlace::InsteadOf(pane) => Place::InsteadOf(pane.as_u64()),
            }),
            agent: AgentKind::from(open.agent) as i32,
            directory: optional_path_text(open.directory.as_ref())?,
            session_id: open.conversation.clone(),
            here: open.here,
            trust_folder: open.trust_folder,
            name: open.name.clone(),
            caller: open.by.pane.map(PaneId::as_u64),
            origin: encode_origin(open.by.origin),
        }
    },
    |open| {
        use chat_open::Place;
        Self {
            place: match member(open.place)? {
                Place::WorkspaceId(id) => ChatPlace::NewTab(workspace(id)),
                Place::Beside(beside) => ChatPlace::Beside {
                    pane: pane(beside.pane_id),
                    direction: split_direction(beside.direction)?,
                },
                Place::InsteadOf(id) => ChatPlace::InsteadOf(pane(id)),
            },
            agent: command_agent_kind(open.agent)?,
            directory: open.directory.map(PathBuf::from),
            conversation: open.session_id,
            here: open.here,
            trust_folder: open.trust_folder,
            name: open.name,
            by: caller(open.caller, open.origin)?,
        }
    },
);

payload!(domain::ChatOpened => ChatOpened,
    |opened| ChatOpened {
        workspace_id: opened.workspace.as_u64(),
        tab_id: opened.tab.as_u64(),
        pane_id: opened.pane.as_u64(),
        already_open: opened.already_open,
    },
    |opened| Self {
        workspace: WorkspaceId::from_u64(opened.workspace_id),
        tab: TabId::from_u64(opened.tab_id),
        pane: pane(opened.pane_id),
        already_open: opened.already_open,
    },
);

payload!(domain::ChatFork => ChatFork,
    |fork| ChatFork {
        pane_id: fork.pane.as_u64(),
        turn: fork.turn.as_ref().map(ToString::to_string),
        caller: fork.by.pane.map(PaneId::as_u64),
        origin: encode_origin(fork.by.origin),
    },
    |fork| Self {
        pane: pane(fork.pane_id),
        turn: fork.turn.map(TurnId::new),
        by: caller(fork.caller, fork.origin)?,
    },
);

payload!(domain::ConversationOpen => ConversationOpen,
    |open| ConversationOpen {
        agent: AgentKind::from(open.agent) as i32,
        session_id: open.session_id.clone(),
        folder: path_text(&open.folder)?,
        workspace_id: open.workspace.map(WorkspaceId::as_u64),
        terminal: open.in_terminal,
        here: open.here,
    },
    |open| Self {
        agent: command_agent_kind(open.agent)?,
        session_id: open.session_id,
        folder: PathBuf::from(open.folder),
        workspace: open.workspace_id.map(WorkspaceId::from_u64),
        in_terminal: open.terminal,
        here: open.here,
    },
);

payload!(domain::ConversationQuery => ConversationQuery,
    |query| ConversationQuery {
        workspace_id: query.workspace.map(WorkspaceId::as_u64),
        agent: query.agent.map_or(0, |agent| AgentKind::from(agent) as i32),
        search: query.search.clone(),
        after: query.after.clone(),
        limit: query.limit,
    },
    |query| Self {
        workspace: query.workspace_id.map(WorkspaceId::from_u64),
        agent: optional_command_agent(query.agent)?,
        search: query.search,
        after: query.after,
        limit: query.limit,
    },
);

payload!(domain::Conversations => Conversations,
    |list| Conversations {
        conversations: list
            .conversations
            .iter()
            .map(|past| {
                Ok(PastConversation {
                    agent: AgentKind::from(past.agent) as i32,
                    session_id: past.session_id.clone(),
                    title: past.title.clone(),
                    folder: path_text(&past.folder)?,
                    folder_missing: past.folder_missing,
                    branch: past.branch.clone(),
                    updated_at: past.updated_at,
                    pane_id: past.pane.map(PaneId::as_u64),
                })
            })
            .collect::<Result<_, String>>()?,
        next: list.next.clone(),
        failures: list
            .failures
            .iter()
            .map(|(agent, message)| ConversationFailure {
                agent: AgentKind::from(*agent) as i32,
                message: message.clone(),
            })
            .collect(),
    },
    |list| Self {
        conversations: every(list.conversations, "conversations", |past| {
            Ok(domain::PastConversation {
                agent: agent_kind(past.agent)?,
                session_id: past.session_id,
                title: past.title,
                folder: PathBuf::from(past.folder),
                folder_missing: past.folder_missing,
                branch: past.branch,
                updated_at: past.updated_at,
                pane: past.pane_id.map(PaneId::from_u64),
            })
        })?,
        next: list.next,
        failures: every(list.failures, "failures", |failure| {
            Ok((agent_kind(failure.agent)?, failure.message))
        })?,
    },
);

payload!(domain::ChatWatch => ChatWatch,
    |watch| ChatWatch {
        pane_id: watch.pane.as_u64(),
        position: watch.position.map(encode_position),
    },
    |watch| Self {
        pane: pane(watch.pane_id),
        position: watch.position.map(decode_position),
    },
);

payload!(domain::ChatPageRequest => ChatPageRequest,
    |page| ChatPageRequest {
        pane_id: page.pane.as_u64(),
        epoch: page.epoch,
        before: page.before,
    },
    |page| Self {
        pane: pane(page.pane_id),
        epoch: page.epoch,
        before: page.before,
    },
);

payload!(domain::ChatPage => ChatPage,
    |page| ChatPage {
        entries: encode_entries(&page.entries),
        turns: page.turns.iter().map(encode_turn).collect(),
        earlier: page.earlier,
        void: page.void,
    },
    |page| Self {
        entries: decode_entries(page.entries)?,
        turns: every(page.turns, "Turns", decode_turn)?,
        earlier: page.earlier,
        void: page.void,
    },
);

payload!(domain::ChatSend => ChatSend,
    |send| ChatSend {
        pane_id: send.pane.as_u64(),
        id: send.id.as_bytes().to_vec(),
        parts: send.parts.iter().map(encode_part).collect(),
        steer: send.steer,
        caller: send.by.pane.map(PaneId::as_u64),
        origin: encode_origin(send.by.origin),
        replaces: send.replaces.as_ref().map(ToString::to_string),
        end_others: send.end_others,
    },
    |send| Self {
        pane: pane(send.pane_id),
        id: message_id(send.id)?,
        parts: every(send.parts, "message parts", decode_part)?,
        steer: send.steer,
        replaces: send.replaces.map(EntryId::new),
        end_others: send.end_others,
        by: caller(send.caller, send.origin)?,
    },
);

payload!(domain::ChatSent => ChatSent,
    |sent| match sent {
        domain::ChatSent::Delivered => ChatSent {
            queued: false,
            ahead: 0,
        },
        domain::ChatSent::Queued { ahead } => ChatSent {
            queued: true,
            ahead: *ahead,
        },
    },
    |sent| if sent.queued {
        Self::Queued { ahead: sent.ahead }
    } else {
        Self::Delivered
    },
);

payload!(domain::ChatMessageRef => ChatMessageRef,
    |message| ChatMessageRef {
        pane_id: message.pane.as_u64(),
        id: message.id.as_bytes().to_vec(),
    },
    |message| Self {
        pane: pane(message.pane_id),
        id: message_id(message.id)?,
    },
);

payload!(domain::ChatDraft => ChatDraft,
    |draft| ChatDraft {
        parts: draft.parts.iter().map(encode_part).collect(),
    },
    |draft| Self {
        parts: every(draft.parts, "message parts", decode_part)?,
    },
);

payload!(domain::ChatWait => ChatWait,
    |wait| ChatWait {
        pane_id: wait.pane.as_u64(),
        id: wait.id.as_bytes().to_vec(),
        timeout_ms: wait.timeout_ms,
        caller: wait.caller.map(PaneId::as_u64),
    },
    |wait| Self {
        pane: pane(wait.pane_id),
        id: message_id(wait.id)?,
        timeout_ms: wait.timeout_ms,
        caller: wait.caller.map(PaneId::from_u64),
    },
);

payload!(domain::ChatWaited => ChatWaited,
    |waited| {
        use chat_waited::Result as Waited;
        ChatWaited {
            result: Some(match waited {
                domain::ChatWaited::Ended { turn, answer } => Waited::Ended(ChatTurnEnded {
                    turn: Some(encode_turn(turn)),
                    answer: answer.clone(),
                }),
                domain::ChatWaited::Blocked { requests } => Waited::Blocked(ChatEntries {
                    entries: encode_entries(requests),
                }),
                domain::ChatWaited::TimedOut { queued } => {
                    Waited::Timeout(ChatWaitTimeout { queued: *queued })
                }
            }),
        }
    },
    |waited| {
        use chat_waited::Result as Waited;
        match member(waited.result)? {
            Waited::Ended(ended) => Self::Ended {
                turn: decode_turn(required(ended.turn, "turn")?)?,
                answer: ended.answer,
            },
            Waited::Blocked(blocked) => Self::Blocked {
                requests: decode_entries(blocked.entries)?,
            },
            Waited::Timeout(timeout) => Self::TimedOut {
                queued: timeout.queued,
            },
        }
    },
);

payload!(domain::ChatRead => ChatRead,
    |read| ChatRead {
        pane_id: read.pane.as_u64(),
        turns: read.turns,
    },
    |read| Self {
        pane: pane(read.pane_id),
        turns: read.turns,
    },
);

payload!(domain::ChatTurns => ChatTurns,
    |turns| ChatTurns {
        turns: turns
            .turns
            .iter()
            .map(|(turn, entries)| ChatTurnContent {
                turn: Some(encode_turn(turn)),
                entries: encode_entries(entries),
            })
            .collect(),
        cut: turns.cut,
    },
    |turns| Self {
        turns: every(turns.turns, "Turns", |content| {
            Ok((
                decode_turn(required(content.turn, "turn")?)?,
                decode_entries(content.entries)?,
            ))
        })?,
        cut: turns.cut,
    },
);

payload!(domain::ChatRequestQuery => ChatRequestQuery,
    |query| ChatRequestQuery {
        pane_id: query.pane.map(PaneId::as_u64),
    },
    |query| Self {
        pane: query.pane_id.map(PaneId::from_u64),
    },
);

payload!(domain::ChatRequests => ChatRequests,
    |requests| ChatRequests {
        requests: requests
            .iter()
            .map(|(pane, entry)| ChatPaneRequest {
                pane_id: pane.as_u64(),
                entry: Some(encode_entry(entry)),
            })
            .collect(),
    },
    |requests| every(requests.requests, "Requests", |request| {
        Ok((
            pane(request.pane_id),
            decode_entry(required(request.entry, "entry")?)?,
        ))
    })?,
);

payload!(domain::ChatRequestPartQuery => ChatRequestPartQuery,
    |query| ChatRequestPartQuery {
        pane_id: query.pane.as_u64(),
        request: query.request.to_string(),
        offset: query.offset,
    },
    |query| Self {
        pane: pane(query.pane_id),
        request: EntryId::new(query.request),
        offset: query.offset,
    },
);

payload!(domain::ChatRequestPart => ChatRequestPart,
    |part| ChatRequestPart {
        total: part.total,
        data: part.data.clone(),
    },
    |part| Self {
        total: part.total,
        data: part.data,
    },
);

payload!(domain::ChatAnswer => ChatAnswer,
    |answer| {
        use chat_answer::Answer;
        ChatAnswer {
            pane_id: answer.pane.as_u64(),
            request: answer.request.to_string(),
            answer: Some(match &answer.answer {
                RequestAnswer::Allow => Answer::Allow(super::Empty {}),
                RequestAnswer::Deny { reason } => Answer::Deny(ChatDeny {
                    reason: reason.clone(),
                }),
                RequestAnswer::Option { id, reason } => Answer::Option(ChatOptionChosen {
                    id: id.clone(),
                    reason: reason.clone(),
                }),
                RequestAnswer::Answers(answers) => Answer::Answers(ChatAnswers {
                    answers: answers
                        .iter()
                        .map(|(question, values)| ChatQuestionAnswer {
                            question: question.clone(),
                            values: values.clone(),
                        })
                        .collect(),
                }),
            }),
            caller: answer.by.pane.map(PaneId::as_u64),
            origin: encode_origin(answer.by.origin),
        }
    },
    |answer| {
        use chat_answer::Answer;
        Self {
            pane: pane(answer.pane_id),
            request: EntryId::new(answer.request),
            answer: match member(answer.answer)? {
                Answer::Allow(_) => RequestAnswer::Allow,
                Answer::Deny(deny) => RequestAnswer::Deny {
                    reason: deny.reason,
                },
                Answer::Option(option) => RequestAnswer::Option {
                    id: option.id,
                    reason: option.reason,
                },
                Answer::Answers(answers) => {
                    bounded(answers.answers.len(), MAX_ITEMS, "answers")?;
                    RequestAnswer::Answers(
                        answers
                            .answers
                            .into_iter()
                            .map(|answer| (answer.question, answer.values))
                            .collect(),
                    )
                }
            },
            by: caller(answer.caller, answer.origin)?,
        }
    },
);

payload!(domain::ChatChange => ChatChange,
    |change| ChatChange {
        pane_id: change.pane.as_u64(),
        agent: change.agent.map_or(0, |agent| AgentKind::from(agent) as i32),
        mode: change.mode.clone(),
        model: change.model.clone(),
        effort: change.effort.clone(),
        speed: change.speed.clone(),
        ultracode: change.ultracode,
        caller: change.by.pane.map(PaneId::as_u64),
        origin: encode_origin(change.by.origin),
    },
    |change| Self {
        pane: pane(change.pane_id),
        agent: optional_command_agent(change.agent)?,
        mode: change.mode,
        model: change.model,
        effort: change.effort,
        speed: change.speed,
        ultracode: change.ultracode,
        by: caller(change.caller, change.origin)?,
    },
);

payload!(domain::Handover => Handover,
    |handover| Handover {
        pane_id: handover.pane.as_u64(),
        to_chat: handover.to_chat,
        end_others: handover.end_others,
    },
    |handover| Self {
        pane: pane(handover.pane_id),
        to_chat: handover.to_chat,
        end_others: handover.end_others,
    },
);

payload!(domain::HandoverProgress => HandoverProgress,
    |progress| HandoverProgress {
        step: encode_handover_step(*progress),
    },
    |progress| decode_handover_step(progress.step)?,
);

payload!(domain::ChatFileQuery => ChatFileQuery,
    |query| ChatFileQuery {
        pane_id: query.pane.as_u64(),
        query: query.query.clone(),
    },
    |query| Self {
        pane: pane(query.pane_id),
        query: query.query,
    },
);

payload!(domain::ChatOfferQuery => ChatOfferQuery,
    |query| ChatOfferQuery {
        agent: super::AgentKind::from(query.agent) as i32,
    },
    |query| Self {
        agent: agent_kind(query.agent)?,
    },
);

payload!(ChatOffer => super::ChatOffer, |offer| encode_offer(offer), |offer| decode_offer(offer)?);

payload!(domain::ChatFiles => ChatFiles,
    |files| ChatFiles {
        files: files
            .iter()
            .map(|file| ChatReference {
                path: file.path.to_string(),
                folder: file.folder,
            })
            .collect(),
    },
    |files| every(files.files, "files", |file| {
        Ok(domain::ChatFile {
            path: relative_path(file.path)?,
            folder: file.folder,
        })
    })?,
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DiffHunk, DiffLine, DiffLineKind, GitChangeStatus, SplitDirection as Split};
    use std::collections::BTreeMap;
    use std::fmt::Debug;

    fn round_trip<T: CallPayload + Debug + PartialEq>(value: T) {
        let bytes = value.to_wire().unwrap().encode_to_vec();
        let wire = T::Wire::decode(bytes.as_slice()).unwrap();
        assert_eq!(T::from_wire(wire).unwrap(), value);
    }

    fn image() -> ChatImage {
        ChatImage {
            id: "0198f0c0-0000-7000-8000-000000000001".into(),
            mime: "image/png".into(),
            name: Some("shot.png".into()),
            bytes: 12,
        }
    }

    fn parts() -> Vec<MessagePart> {
        vec![
            MessagePart::Image(image()),
            MessagePart::Text("look at ".into()),
            MessagePart::Reference {
                path: "src/main.rs".into(),
                folder: false,
            },
            MessagePart::File("/tmp/notes.txt".into()),
        ]
    }

    fn dev() -> Sender {
        Sender {
            kind: SenderKind::Agent,
            name: Some("dev-1".into()),
            origin: Origin::Cli,
        }
    }

    fn diff() -> ToolDiff {
        ToolDiff {
            path: "src/new.rs".into(),
            old_path: Some("src/old.rs".into()),
            status: GitChangeStatus::Renamed,
            stat: GitDiffStat {
                added: 1,
                deleted: 0,
            },
            hunks: vec![DiffHunk {
                old_start: 1,
                old_lines: 0,
                new_start: 1,
                new_lines: 1,
                lines: vec![DiffLine {
                    kind: DiffLineKind::Added,
                    old_number: None,
                    new_number: Some(1),
                    text: "fn main() {}".into(),
                }],
            }],
        }
    }

    fn entry(order: i64, content: EntryContent) -> Entry {
        Entry {
            id: EntryId::new(format!("entry-{order}")),
            order,
            turn: Some(TurnId::new("turn-1")),
            parent: (order > 5).then(|| EntryId::new("entry-5")),
            at: Some(1_767_000_000_000),
            ended_at: None,
            status: EntryStatus::Running,
            summary: "a line".into(),
            cut: Some(90_000),
            content,
        }
    }

    fn permission() -> RequestContent {
        RequestContent {
            kind: RequestKind::Permission {
                category: ToolCategory::Run,
                tool: "Bash".into(),
                title: "Run the tests".into(),
                reason: Some("to see".into()),
                input: "cargo test".into(),
                diffs: vec![diff()],
                call: Some(EntryId::new("entry-5")),
            },
            options: vec![RequestOption {
                id: "always".into(),
                meaning: OptionMeaning::AllowAlways,
                label: Some("Yes, and do not ask again".into()),
                rule: Some(AllowRule {
                    text: "Bash(cargo test:*)".into(),
                    reach: RuleReach::Folder,
                    in_terminal: true,
                }),
            }],
            blocking: true,
            state: RequestState::Answered {
                outcome: RequestOutcome::AlwaysAllowed,
                by: Some(dev()),
                text: "Bash(cargo test:*)".into(),
            },
        }
    }

    fn question() -> RequestContent {
        RequestContent {
            kind: RequestKind::Question {
                message: Some("Before I go on".into()),
                questions: vec![Question {
                    id: "q1".into(),
                    header: Some("Port".into()),
                    text: "Which port?".into(),
                    options: vec![QuestionOption {
                        id: "8080".into(),
                        label: "8080".into(),
                        description: Some("the usual".into()),
                        preview: Some("`8080`".into()),
                    }],
                    multiple: true,
                    own_words: true,
                    format: QuestionFormat::Integer,
                    secret: true,
                    required: true,
                }],
            },
            options: Vec::new(),
            blocking: false,
            state: RequestState::Waiting,
        }
    }

    fn entries() -> Vec<Entry> {
        [
            EntryContent::User(UserMessage {
                id: Some(MessageId::from_u128(7)),
                sender: Some(dev()),
                parts: parts(),
                steered: true,
                unconfirmed: true,
            }),
            EntryContent::Answer {
                text: "**done**".into(),
            },
            EntryContent::Thought { text: "hm".into() },
            EntryContent::Tool(ToolCall {
                category: ToolCategory::Edit,
                name: "Edit".into(),
                title: "src/new.rs".into(),
                input: "{}".into(),
                output: "ok".into(),
                diffs: vec![diff()],
                images: vec![image()],
                exit_code: Some(-1),
            }),
            EntryContent::Todo(vec![TodoItem {
                text: "test".into(),
                status: TodoStatus::Running,
            }]),
            EntryContent::Request(permission()),
            EntryContent::Request(question()),
            EntryContent::Request(RequestContent {
                kind: RequestKind::PlanReview {
                    plan: "# Plan".into(),
                },
                options: Vec::new(),
                blocking: true,
                state: RequestState::Unsupported,
            }),
            EntryContent::Marker(Marker {
                kind: MarkerKind::ModeChanged,
                text: "acceptEdits".into(),
                by: Some(dev()),
            }),
            EntryContent::Unknown {
                kind: "hologram".into(),
            },
        ]
        .into_iter()
        .zip(-3..)
        .map(|(content, order)| entry(order, content))
        .collect()
    }

    fn turn() -> Turn {
        Turn {
            id: TurnId::new("turn-1"),
            message: Some(MessageId::from_u128(7)),
            sender: Some(dev()),
            started_at: Some(1),
            ended_at: Some(2),
            outcome: TurnOutcome::Lost,
            detail: Some("killed".into()),
            cut_by_restart: true,
        }
    }

    fn update() -> ChatUpdate {
        let mut problem = ChatProblem::new(ChatProblemKind::HeldElsewhere, "held");
        problem.pane = Some(PaneId::from_u64(9));
        ChatUpdate {
            position: ChatPosition {
                epoch: 3,
                revision: 40,
            },
            replace: true,
            caught_up: false,
            state: Some(Box::new(ChatState {
                phase: ChatPhase::Problem(problem),
                empty: false,
                history: ChatHistory::Unreadable("no such file".into()),
                turn: Some(TurnId::new("turn-1")),
                requests: vec![EntryId::new("entry-2")],
                mode: Some("plan".into()),
                model: Some("opus".into()),
                effort: Some("high".into()),
                speed: Some("fast".into()),
                ultracode: true,
                context: Some(ContextUse { used: 1, total: 2 }),
                todo: vec![TodoItem {
                    text: "test".into(),
                    status: TodoStatus::Completed,
                }],
                subagents: vec![RunningStep::new(EntryId::new("entry-5"), "look")],
                background: vec![RunningStep {
                    entry: EntryId::new("entry-6"),
                    title: "serve".into(),
                    stopping: true,
                }],
                working: true,
                suggestion: parts(),
            })),
            queue: Some(ChatQueue {
                messages: vec![QueuedMessage {
                    id: MessageId::from_u128(8),
                    sender: Sender::user(Origin::Phone),
                    parts: parts(),
                    cut: true,
                    queued_at: 5,
                    command: true,
                    replaces: Some(EntryId::new("entry-2")),
                }],
                paused: Some(PauseReason::ServerRestarted),
            }),
            offer: Some(Box::new(ChatOffer {
                abilities: ChatAbilities {
                    steer: true,
                    compact: false,
                    hand_over: false,
                    edit: true,
                    edit_compacted: false,
                    fork: true,
                    ultracode: true,
                    stop_steps: true,
                },
                modes: vec![ChatChoice {
                    id: "plan".into(),
                    label: "Plan".into(),
                    description: None,
                }],
                models: vec![ChatModel {
                    id: "opus".into(),
                    label: "Opus".into(),
                    description: Some("large".into()),
                    efforts: vec![ChatChoice {
                        id: "high".into(),
                        label: "High".into(),
                        description: None,
                    }],
                    speeds: vec![ChatChoice {
                        id: "fast".into(),
                        label: "Fast".into(),
                        description: Some("2x".into()),
                    }],
                    takes_images: true,
                }],
                commands: vec![ChatCommand {
                    name: "compact".into(),
                    description: None,
                    hint: Some("[instructions]".into()),
                }],
            })),
            turns: vec![turn()],
            changes: entries()
                .into_iter()
                .map(|entry| EntryChange::Put(Box::new(entry)))
                .chain([EntryChange::Append {
                    id: EntryId::new("entry--2"),
                    at: 8,
                    text: "!".into(),
                }])
                .collect(),
            earlier: true,
        }
    }

    #[test]
    fn everything_a_chat_says_crosses_the_wire() {
        round_trip(update());
        round_trip(ChatUpdate {
            state: Some(Box::default()),
            queue: Some(ChatQueue::default()),
            offer: Some(Box::default()),
            ..ChatUpdate::default()
        });
        round_trip(domain::ChatPage {
            entries: entries(),
            turns: vec![turn()],
            earlier: true,
            void: false,
        });
        round_trip(domain::ChatTurns {
            turns: vec![(turn(), entries())],
            cut: true,
        });
        round_trip(vec![(
            PaneId::from_u64(1),
            entry(2, EntryContent::Request(question())),
        )]);
        for waited in [
            domain::ChatWaited::Ended {
                turn: turn(),
                answer: Some("done".into()),
            },
            domain::ChatWaited::Blocked {
                requests: vec![entry(2, EntryContent::Request(permission()))],
            },
            domain::ChatWaited::TimedOut { queued: true },
        ] {
            round_trip(waited);
        }
        round_trip(domain::ChatSent::Delivered);
        round_trip(domain::ChatSent::Queued { ahead: 2 });
        round_trip(domain::ChatDraft { parts: parts() });
        round_trip(domain::ChatRequestPart {
            total: 9,
            data: vec![1, 2],
        });
        round_trip(domain::ChatOpened {
            workspace: WorkspaceId::from_u64(1),
            tab: TabId::from_u64(2),
            pane: PaneId::from_u64(3),
            already_open: true,
        });
        round_trip(domain::Conversations {
            conversations: vec![domain::PastConversation {
                agent: crate::AgentKind::Codex,
                session_id: "s".into(),
                title: "fix it".into(),
                folder: "/work/a".into(),
                folder_missing: true,
                branch: Some("main".into()),
                updated_at: 6,
                pane: Some(PaneId::from_u64(3)),
            }],
            next: Some("50".into()),
            failures: vec![(crate::AgentKind::Claude, "unreadable".into())],
        });
        round_trip(domain::HandoverProgress::Waiting);
        round_trip(vec![domain::ChatFile {
            path: "src".into(),
            folder: true,
        }]);
    }

    #[test]
    fn everything_asked_of_a_chat_crosses_the_wire() {
        let pane = PaneId::from_u64(3);
        let by = Caller {
            pane: Some(PaneId::from_u64(4)),
            origin: Origin::Cli,
        };
        for place in [
            ChatPlace::NewTab(WorkspaceId::from_u64(1)),
            ChatPlace::Beside {
                pane,
                direction: Split::Horizontal,
            },
            ChatPlace::InsteadOf(pane),
        ] {
            round_trip(domain::ChatOpen {
                place,
                agent: crate::AgentKind::Claude,
                directory: Some("/work/a".into()),
                conversation: Some("s".into()),
                here: true,
                trust_folder: true,
                name: Some("dev-1".into()),
                by,
            });
        }
        round_trip(domain::ConversationOpen {
            agent: crate::AgentKind::Codex,
            session_id: "s".into(),
            folder: "/work/a".into(),
            workspace: Some(WorkspaceId::from_u64(1)),
            in_terminal: true,
            here: true,
        });
        round_trip(domain::ConversationQuery::default());
        round_trip(domain::ConversationQuery {
            workspace: Some(WorkspaceId::from_u64(1)),
            agent: Some(crate::AgentKind::Codex),
            search: Some("fix".into()),
            after: Some("50".into()),
            limit: 50,
        });
        round_trip(domain::ChatWatch {
            pane,
            position: None,
        });
        round_trip(domain::ChatWatch {
            pane,
            position: Some(ChatPosition {
                epoch: 1,
                revision: 2,
            }),
        });
        round_trip(domain::ChatPageRequest {
            pane,
            epoch: 1,
            before: -4,
        });
        round_trip(domain::ChatSend {
            pane,
            id: MessageId::from_u128(9),
            parts: parts(),
            steer: true,
            replaces: Some(EntryId::new("entry-2")),
            end_others: true,
            by,
        });
        round_trip(domain::ChatFork {
            pane,
            turn: Some(TurnId::new("turn-1")),
            by,
        });
        round_trip(domain::ChatMessageRef {
            pane,
            id: MessageId::from_u128(9),
        });
        round_trip(domain::ChatWait {
            pane,
            id: MessageId::from_u128(9),
            timeout_ms: 5,
            caller: Some(pane),
        });
        round_trip(domain::ChatRead { pane, turns: 2 });
        round_trip(domain::ChatRequestQuery { pane: Some(pane) });
        round_trip(domain::ChatRequestPartQuery {
            pane,
            request: EntryId::new("entry-2"),
            offset: 7,
        });
        for answer in [
            RequestAnswer::Allow,
            RequestAnswer::Deny {
                reason: Some("not now".into()),
            },
            RequestAnswer::Option {
                id: "always".into(),
                reason: None,
            },
            RequestAnswer::Answers(BTreeMap::from([("q1".into(), vec!["8080".into()])])),
        ] {
            round_trip(domain::ChatAnswer {
                pane,
                request: EntryId::new("entry-2"),
                answer,
                by,
            });
        }
        round_trip(domain::ChatActor { pane, by });
        round_trip(domain::ChatStepRef {
            pane,
            entry: EntryId::new("entry-6"),
            by,
        });
        round_trip(domain::ChatChange {
            pane,
            agent: Some(crate::AgentKind::Codex),
            mode: Some("plan".into()),
            model: None,
            effort: Some("high".into()),
            speed: Some("fast".into()),
            ultracode: Some(false),
            by,
        });
        round_trip(domain::Handover {
            pane,
            to_chat: true,
            end_others: true,
        });
        round_trip(domain::ChatFileQuery {
            pane,
            query: "ma".into(),
        });
    }

    /// What a newer peer adds is shown as unknown or left out, never read as success and
    /// never the end of the connection.
    #[test]
    fn what_a_newer_peer_adds_stays_visible() {
        let mut wire = encode_entry(&entry(1, EntryContent::Answer { text: "x".into() }));
        wire.content = None;
        wire.status = 99;
        let read = decode_entry(wire).unwrap();
        assert_eq!(read.summary, "a line");
        assert_eq!(read.status, EntryStatus::Unknown);
        assert_eq!(read.content, EntryContent::Unknown { kind: "".into() });

        let mut wire = encode_request(&question());
        wire.kind = None;
        assert_eq!(decode_request(wire).unwrap().kind, RequestKind::Unknown);
        let mut wire = encode_request(&question());
        wire.state = None;
        assert!(!decode_request(wire).unwrap().is_waiting());

        let mut wire = encode_turn(&turn());
        wire.outcome = 99;
        assert_eq!(decode_turn(wire).unwrap().outcome, TurnOutcome::Unknown);

        // A part the Server does not know is no message it could deliver, but one it shows.
        let part = ChatMessagePart { part: None };
        let send = ChatSend {
            pane_id: 1,
            id: vec![0; 16],
            parts: vec![part.clone()],
            steer: false,
            caller: None,
            origin: ChatOrigin::Cli as i32,
            replaces: None,
            end_others: false,
        };
        assert_eq!(domain::ChatSend::from_wire(send), Err(WireError::Unknown));
        let mut wire = encode_entry(&entries()[0]);
        let Some(chat_entry::Content::User(user)) = &mut wire.content else {
            unreachable!("the first is the user's");
        };
        user.parts.push(part);
        let EntryContent::User(user) = decode_entry(wire).unwrap().content else {
            panic!("still the user's");
        };
        assert_eq!(user.parts, parts());
    }

    #[test]
    fn a_large_request_and_a_stored_message_read_back_whole() {
        let request = permission();
        assert_eq!(
            decode_chat_request(&encode_chat_request(&request)),
            Ok(request)
        );
        assert_eq!(
            decode_chat_message(&encode_chat_message(&parts())),
            Ok(parts())
        );
        assert_eq!(decode_chat_sender(&encode_chat_sender(&dev())), Ok(dev()));
        // An image is fetched by its id, which is no path.
        let mut bad = image();
        bad.id = "../config".into();
        assert!(decode_chat_message(&encode_chat_message(&[MessagePart::Image(bad)])).is_err());
    }
}
