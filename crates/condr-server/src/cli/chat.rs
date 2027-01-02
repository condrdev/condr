//! What `condr agent` does with an Agent in a Chat (ADR 0115): the commands only a Chat
//! takes, and its part of `start`, `prompt` and `wait`. What the conversation holds is
//! printed as JSON here.

use super::pane::caller_pane;
use super::workspace::caller_workspace;
use super::*;
use condr_client::chat::RequestParts;
use condr_core::chat::{
    Entry, EntryContent, EntryId, MessageId, MessagePart, Origin, RequestAnswer, RequestContent,
    RequestKind, RequestState, RunningStep, Sender, ToolDiff, Turn, TurnId, plain_text,
};
use condr_core::protocol::{
    AgentChat, AgentInfo, AgentRequest, AgentResponse, AgentWait, Answer, Caller, ChatActor,
    ChatAnswer, ChatChange, ChatFork, ChatOpen, ChatPlace, ChatRead, ChatRequest, ChatRequestQuery,
    ChatSend, ChatSent, ChatStepRef, ChatWait, ChatWaited, ConversationQuery, PastConversation,
    kind,
};
use condr_core::{DiffHunk, DiffLineKind};
use std::collections::BTreeMap;

/// How many past conversations one Call asks for; `sessions` asks until it has them all.
const CONVERSATIONS_AT_ONCE: u32 = 200;

/// A Call to `ChatService` and its method's own response.
macro_rules! ask {
    ($client:expr, $method:ident($request:expr)) => {
        match $client.call(ChatRequest::$method($request))? {
            Answer::$method { outcome, .. } => outcome?,
            _ => unreachable!("a Call is answered as its own method"),
        }
    };
}

/// Refuses a Server without Chats.
pub(super) fn takes_chats(client: &ClientConnection) -> Result<(), CliError> {
    if client.has_chats() {
        return Ok(());
    }
    Err(CliError::new(
        "feature_unavailable",
        "this Server has no Chats: it predates them or was built without them",
    ))
}

/// Who runs this command: the Pane it runs in, whose Agent or Team Member then sends.
pub(super) fn caller(device: Option<&str>) -> Caller {
    Caller {
        pane: caller_pane(device).ok().map(PaneId::from_u64),
        origin: Origin::Cli,
    }
}

/// The Agent `target` names, by name or Pane id; `None` leaves the Server to say why.
pub(super) fn find_agent(
    client: &mut ClientConnection,
    target: &str,
) -> Result<Option<AgentInfo>, CliError> {
    let AgentResponse::ListAgents(agents) = client.agent(AgentRequest::ListAgents(()))?? else {
        unreachable!("a Call is answered as its own method")
    };
    let pane = target.parse().ok().map(PaneId::from_u64);
    Ok(agents
        .into_iter()
        .find(|agent| Some(agent.pane_id) == pane || agent.name.as_deref() == Some(target)))
}

/// The Pane of the Chat `target` names, for a command only a Chat takes.
pub(super) fn chat_pane(client: &mut ClientConnection, target: &str) -> Result<PaneId, CliError> {
    Ok(chat_agent(client, target)?.0)
}

fn chat_agent(
    client: &mut ClientConnection,
    target: &str,
) -> Result<(PaneId, AgentChat), CliError> {
    takes_chats(client)?;
    let agent = find_agent(client, target)?.ok_or_else(|| {
        CliError::new(
            kind::AGENT_NOT_FOUND,
            format!("no agent named {target} or in that Pane"),
        )
    })?;
    let pane = agent.pane_id.as_u64();
    match agent.chat {
        Some(chat) => Ok((agent.pane_id, chat)),
        None => Err(CliError::new(
            kind::AGENT_NOT_CHAT,
            format!("the agent in pane {pane} is in a terminal; use `condr pane read {pane}`"),
        )),
    }
}

/// What `agent start --chat` opens in the Pane.
pub(super) struct Start {
    pub(super) name: String,
    pub(super) kind: AgentKind,
    pub(super) pane: PaneId,
    pub(super) trust_folder: bool,
    pub(super) resume: Option<String>,
    pub(super) here: bool,
    pub(super) timeout_ms: u64,
}

/// Puts a Chat in the place of the Pane's idle shell and waits until its Agent is there.
pub(super) fn start(
    client: &mut ClientConnection,
    device: Option<&str>,
    start: Start,
) -> Result<Value, CliError> {
    takes_chats(client)?;
    let by = caller(device);
    let target = start.pane.as_u64().to_string();
    // The Chat may be here from the start that was refused for that.
    let refused = start.trust_folder
        && find_agent(client, &target)?.is_some_and(|agent| {
            agent.chat.is_some()
                && agent.agent.kind == start.kind
                && agent.agent.state == AgentState::Blocked
                && agent.name.as_ref() == Some(&start.name)
        });
    if refused {
        let pane = start.pane;
        ask!(client, TrustChatFolder(ChatActor { pane, by }));
    } else {
        let place = ChatPlace::InsteadOf(start.pane);
        let open = ChatOpen {
            conversation: start.resume,
            here: start.here,
            trust_folder: start.trust_folder,
            name: Some(start.name),
            ..ChatOpen::new(place, start.kind, by)
        };
        super::agent::once_ready(|| match client.call(ChatRequest::OpenChat(open.clone()))? {
            Answer::OpenChat { outcome, .. } => Ok(outcome),
            _ => unreachable!("a Call is answered as its own method"),
        })?;
    }
    let AgentResponse::WaitAgent(agent) = client.agent(AgentRequest::WaitAgent(AgentWait {
        target,
        until: AgentState::SETTLED.to_vec(),
        timeout_ms: start.timeout_ms,
    }))??
    else {
        unreachable!("a Call is answered as its own method")
    };
    if agent.agent.state == AgentState::Error {
        return Err(CliError::new(
            kind::AGENT_NOT_READY,
            agent
                .agent
                .detail
                .unwrap_or_else(|| "the Chat did not start; its name remains available".into()),
        ));
    }
    // Nothing else holds up a Chat no one has said anything in.
    if agent.agent.state == AgentState::Blocked && !start.trust_folder {
        return Err(CliError::new(
            kind::FOLDER_NOT_TRUSTED,
            format!(
                "{} was never told to trust this folder, whose hooks and MCP servers would run; its Chat in pane {pane} waits, and `condr agent trust {pane}` goes on",
                start.kind.label(),
                pane = start.pane.as_u64()
            ),
        ));
    }
    Ok(json!({ "agent": super::agent::agent_info(agent) }))
}

pub(super) struct Prompt {
    pub text: String,
    pub steer: bool,
    pub replaces: Option<String>,
    pub end_others: bool,
    /// How long to wait for the message's own Turn.
    pub wait: Option<u64>,
}

pub(super) fn prompt(
    client: &mut ClientConnection,
    device: Option<&str>,
    agent: AgentInfo,
    prompt: Prompt,
) -> Result<Value, CliError> {
    let wait = prompt.wait;
    let pane = agent.pane_id;
    let by = caller(device);
    if wait.is_some() {
        not_itself(device, &agent)?;
    }
    let id = MessageId::from_uuid(uuid::Uuid::now_v7());
    let sent = ask!(
        client,
        SendChatMessage(ChatSend {
            steer: prompt.steer,
            replaces: prompt.replaces.map(EntryId::new),
            end_others: prompt.end_others,
            ..ChatSend::new(pane, id, vec![MessagePart::Text(prompt.text)], by)
        })
    );
    let mut result = match (wait, sent) {
        (None, ChatSent::Delivered) => json!({ "status": "delivered" }),
        (None, ChatSent::Queued { ahead }) => json!({ "status": "queued", "ahead": ahead }),
        (Some(timeout_ms), _) => {
            let waited = ask!(
                client,
                WaitForChatMessage(ChatWait {
                    pane,
                    id,
                    timeout_ms,
                    caller: by.pane,
                })
            );
            match waited {
                ChatWaited::Ended { turn, answer } => json!({
                    "status": "delivered",
                    "outcome": turn.outcome,
                    "detail": turn.detail,
                    "answer": answer,
                }),
                ChatWaited::Blocked { requests } => json!({
                    "status": "delivered",
                    "outcome": "blocked",
                    "requests": requests
                        .into_iter()
                        .map(|request| whole_request(client, pane, request))
                        .collect::<Result<Vec<_>, _>>()?,
                }),
                ChatWaited::TimedOut { queued } => json!({
                    "status": if queued { "queued" } else { "delivered" },
                    "outcome": "timeout",
                }),
            }
        }
    };
    result["message_id"] = id.to_string().into();
    let agent = find_agent(client, &pane.as_u64().to_string())?.unwrap_or(agent);
    result["agent"] = super::agent::agent_info(agent);
    Ok(result)
}

pub(super) fn fork(
    client: &mut ClientConnection,
    device: Option<&str>,
    target: &str,
    through: Option<String>,
) -> Result<Value, CliError> {
    let pane = chat_pane(client, target)?;
    let turn = through.map(TurnId::new);
    let by = caller(device);
    let opened = ask!(client, ForkChat(ChatFork { pane, turn, by }));
    Ok(json!({ "pane_id": opened.pane.as_u64() }))
}

/// An Agent's own Turn cannot end while it waits for that.
pub(super) fn not_itself(device: Option<&str>, agent: &AgentInfo) -> Result<(), CliError> {
    if agent.chat.is_none() || caller(device).pane != Some(agent.pane_id) {
        return Ok(());
    }
    Err(CliError::new(
        kind::WAITS_FOR_ITSELF,
        "an agent cannot wait for its own Chat; send without --wait",
    ))
}

pub(super) fn read(
    client: &mut ClientConnection,
    target: &str,
    turns: u32,
) -> Result<Value, CliError> {
    let pane = chat_pane(client, target)?;
    let read = ask!(client, GetChatTurns(ChatRead { pane, turns }));
    Ok(json!({
        "pane_id": pane.as_u64(),
        "turns": read.turns.iter().map(|(turn, entries)| {
            let mut info = turn_info(turn);
            info["entries"] = entries.iter().map(entry_info).collect();
            info
        }).collect::<Vec<_>>(),
        "cut": read.cut,
    }))
}

pub(super) fn requests(
    client: &mut ClientConnection,
    target: Option<&str>,
) -> Result<Value, CliError> {
    takes_chats(client)?;
    let pane = target.map(|target| chat_pane(client, target)).transpose()?;
    let requests = ask!(client, ListChatRequests(ChatRequestQuery { pane }))
        .into_iter()
        .map(|(pane, request)| whole_request(client, pane, request))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({ "requests": requests }))
}

pub(super) fn answer(
    client: &mut ClientConnection,
    device: Option<&str>,
    target: &str,
    request: String,
    answer: RequestAnswer,
) -> Result<Value, CliError> {
    let pane = chat_pane(client, target)?;
    ask!(
        client,
        AnswerChatRequest(ChatAnswer {
            pane,
            request: EntryId::new(request),
            answer,
            by: caller(device),
        })
    );
    Ok(json!({ "ok": true }))
}

/// `--answers`: each question's id with one answer or a list of them.
pub(super) fn parse_answers(text: &str) -> Result<BTreeMap<String, Vec<String>>, CliError> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Values {
        One(String),
        Several(Vec<String>),
    }
    let answers: BTreeMap<String, Values> = serde_json::from_str(text).map_err(|error| {
        CliError::new(
            "invalid_answers",
            format!("--answers takes {{\"<question id>\": [\"<answer>\"]}}: {error}"),
        )
    })?;
    Ok(answers
        .into_iter()
        .map(|(question, values)| match values {
            Values::One(value) => (question, vec![value]),
            Values::Several(values) => (question, values),
        })
        .collect())
}

pub(super) fn background(client: &mut ClientConnection, target: &str) -> Result<Value, CliError> {
    let (_, chat) = chat_agent(client, target)?;
    let steps = |steps: Vec<RunningStep>| {
        let step = |step: RunningStep| {
            json!({
                "id": step.entry.as_str(),
                "title": step.title,
                "stopping": step.stopping,
            })
        };
        steps.into_iter().map(step).collect::<Vec<_>>()
    };
    Ok(json!({
        "subagents": steps(chat.subagents),
        "background": steps(chat.background),
    }))
}

pub(super) fn stop(
    client: &mut ClientConnection,
    device: Option<&str>,
    target: &str,
    id: String,
) -> Result<Value, CliError> {
    let pane = chat_pane(client, target)?;
    let (entry, by) = (EntryId::new(id), caller(device));
    ask!(client, StopChatStep(ChatStepRef { pane, entry, by }));
    Ok(json!({ "ok": true }))
}

pub(super) fn interrupt(
    client: &mut ClientConnection,
    device: Option<&str>,
    target: &str,
) -> Result<Value, CliError> {
    let pane = chat_pane(client, target)?;
    let by = caller(device);
    ask!(client, InterruptChat(ChatActor { pane, by }));
    Ok(json!({ "ok": true }))
}

pub(super) fn go_on(
    client: &mut ClientConnection,
    device: Option<&str>,
    target: &str,
) -> Result<Value, CliError> {
    let pane = chat_pane(client, target)?;
    let by = caller(device);
    ask!(client, ContinueChat(ChatActor { pane, by }));
    Ok(json!({ "ok": true }))
}

pub(super) fn trust(
    client: &mut ClientConnection,
    device: Option<&str>,
    target: &str,
) -> Result<Value, CliError> {
    let pane = chat_pane(client, target)?;
    let by = caller(device);
    ask!(client, TrustChatFolder(ChatActor { pane, by }));
    Ok(json!({ "ok": true }))
}

pub(super) fn set(client: &mut ClientConnection, change: ChatChange) -> Result<Value, CliError> {
    ask!(client, SetChat(change));
    Ok(json!({ "ok": true }))
}

/// What the agent CLIs recorded: in the Workspace's folder and below, the calling Pane's by
/// default, or with `all` on the whole Device.
pub(super) fn sessions(
    client: &mut ClientConnection,
    device: Option<&str>,
    workspace: Option<u64>,
    all: bool,
    agent: Option<AgentKind>,
    search: Option<String>,
) -> Result<Value, CliError> {
    takes_chats(client)?;
    let session = client.session()?;
    let workspace = match workspace {
        Some(id) => Some(find_workspace(&session, id)?.id()),
        None if all => None,
        None => Some(caller_workspace(&session, device).ok_or_else(|| {
            CliError::new(
                "workspace_not_found",
                "not running in a Condr Pane of this Device; pass --workspace or --all",
            )
        })?),
    };
    let mut query = ConversationQuery {
        workspace,
        agent,
        search,
        after: None,
        limit: CONVERSATIONS_AT_ONCE,
    };
    let mut sessions = Vec::new();
    loop {
        let page = ask!(client, ListConversations(query.clone()));
        sessions.extend(page.conversations.iter().map(session_info));
        if page.next.is_none() {
            return Ok(json!({
                "sessions": sessions,
                "failures": page.failures.iter().map(|(agent, message)| json!({
                    "agent": agent.id(),
                    "message": message,
                })).collect::<Vec<_>>(),
            }));
        }
        query.after = page.next;
    }
}

fn session_info(conversation: &PastConversation) -> Value {
    json!({
        "session_id": conversation.session_id,
        "agent": conversation.agent.id(),
        "title": conversation.title,
        "folder": conversation.folder,
        "folder_missing": conversation.folder_missing,
        "branch": conversation.branch,
        "updated_at": conversation.updated_at,
        "pane_id": conversation.pane.map(PaneId::as_u64),
    })
}

pub(super) fn sender_info(sender: &Sender) -> Value {
    json!({
        "kind": sender.kind,
        "name": sender.name,
        "origin": sender.origin,
    })
}

fn turn_info(turn: &Turn) -> Value {
    json!({
        "id": turn.id.as_str(),
        "message_id": turn.message.map(|id| id.to_string()),
        "from": turn.sender.as_ref().map(sender_info),
        "started_at": turn.started_at,
        "ended_at": turn.ended_at,
        "outcome": turn.outcome,
        "detail": turn.detail,
        "cut_by_restart": turn.cut_by_restart,
    })
}

/// A Request in an answer about Requests: whole, however long, since no one may allow what
/// they were not shown.
fn whole_request(
    client: &mut ClientConnection,
    pane: PaneId,
    mut entry: Entry,
) -> Result<Value, CliError> {
    if entry.cut.is_some() {
        let mut parts = RequestParts::default();
        let request = loop {
            let part = ask!(client, GetChatRequest(parts.next(pane, entry.id.clone())));
            if let Some(request) = parts
                .take(part)
                .map_err(|error| CliError::new("io", error))?
            {
                break request;
            }
        };
        entry.content = EntryContent::Request(request);
        entry.cut = None;
    }
    let mut info = entry_info(&entry);
    info["pane_id"] = pane.as_u64().into();
    Ok(info)
}

/// An Entry: what every kind has, then what its `type` does.
fn entry_info(entry: &Entry) -> Value {
    let mut info = json!({
        "id": entry.id.as_str(),
        "status": entry.status,
        "at": entry.at,
        "ended_at": entry.ended_at,
        "parent": entry.parent.as_ref().map(EntryId::as_str),
        "summary": entry.summary,
        // How many bytes it had, when what follows was cut.
        "cut": entry.cut,
    });
    let content = match &entry.content {
        EntryContent::User(message) => json!({
            "type": "user",
            "message_id": message.id.map(|id| id.to_string()),
            "from": message.sender.as_ref().map(sender_info),
            "text": plain_text(&message.parts),
            "images": message.parts.iter().filter(|part| matches!(part, MessagePart::Image(_))).count(),
            "steered": message.steered,
            "unconfirmed": message.unconfirmed,
        }),
        EntryContent::Answer { text } => json!({ "type": "answer", "text": text }),
        EntryContent::Thought { text } => json!({ "type": "thought", "text": text }),
        EntryContent::Tool(tool) => json!({
            "type": "tool",
            "category": tool.category,
            "tool": tool.name,
            "title": tool.title,
            "input": tool.input,
            "output": tool.output,
            "diffs": diffs(&tool.diffs),
            "images": tool.images.len(),
            "exit_code": tool.exit_code,
        }),
        EntryContent::Todo(items) => json!({
            "type": "todo",
            "items": items.iter().map(|item| json!({
                "text": item.text,
                "status": item.status,
            })).collect::<Vec<_>>(),
        }),
        EntryContent::Request(request) => request_info(request),
        EntryContent::Marker(marker) => json!({
            "type": "marker",
            "marker": marker.kind,
            "text": marker.text,
            "by": marker.by.as_ref().map(sender_info),
        }),
        EntryContent::Unknown { kind } => json!({ "type": "unknown", "kind": kind }),
    };
    extend(&mut info, content);
    info
}

fn request_info(request: &RequestContent) -> Value {
    let mut info = match &request.kind {
        RequestKind::Permission {
            category,
            tool,
            title,
            reason,
            input,
            diffs: changed,
            call,
        } => json!({
            "type": "permission",
            "category": category,
            "tool": tool,
            "title": title,
            "reason": reason,
            "input": input,
            "diffs": diffs(changed),
            "call": call.as_ref().map(EntryId::as_str),
        }),
        RequestKind::Question { message, questions } => json!({
            "type": "question",
            "message": message,
            "questions": questions.iter().map(|question| json!({
                "id": question.id,
                "header": question.header,
                "text": question.text,
                "options": question.options.iter().map(|option| json!({
                    "id": option.id,
                    "label": option.label,
                    "description": option.description,
                    "preview": option.preview,
                })).collect::<Vec<_>>(),
                "multiple": question.multiple,
                "own_words": question.own_words,
                "format": question.format,
                "secret": question.secret,
                "required": question.required,
            })).collect::<Vec<_>>(),
        }),
        RequestKind::PlanReview { plan } => json!({ "type": "plan_review", "plan": plan }),
        RequestKind::Unknown => json!({ "type": "unknown_request" }),
    };
    info["options"] = request
        .options
        .iter()
        .map(|option| {
            json!({
                "id": option.id,
                "meaning": option.meaning,
                "label": option.label,
                "rule": option.rule.as_ref().map(|rule| json!({
                    "text": rule.text,
                    "reach": rule.reach,
                    "in_terminal": rule.in_terminal,
                })),
            })
        })
        .collect();
    info["blocking"] = request.blocking.into();
    info["state"] = match &request.state {
        RequestState::Waiting => "waiting",
        RequestState::Answered { .. } => "answered",
        RequestState::Withdrawn => "withdrawn",
        RequestState::Unsupported => "unsupported",
    }
    .into();
    if let RequestState::Answered { outcome, by, text } = &request.state {
        info["answered"] = json!({
            "outcome": outcome,
            "by": by.as_ref().map(sender_info),
            "text": text,
        });
    }
    info
}

fn diffs(diffs: &[ToolDiff]) -> Value {
    diffs
        .iter()
        .map(|diff| {
            json!({
                "path": diff.path,
                "old_path": diff.old_path,
                "added": diff.stat.added,
                "deleted": diff.stat.deleted,
                "patch": patch(&diff.hunks),
            })
        })
        .collect()
}

/// The hunks as a unified diff has them.
fn patch(hunks: &[DiffHunk]) -> String {
    let mut patch = String::new();
    for hunk in hunks {
        patch.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines
        ));
        for line in &hunk.lines {
            patch.push(match line.kind {
                DiffLineKind::Context => ' ',
                DiffLineKind::Added => '+',
                DiffLineKind::Removed => '-',
            });
            patch.push_str(&line.text);
            patch.push('\n');
        }
    }
    patch
}

fn extend(info: &mut Value, more: Value) {
    if let (Value::Object(info), Value::Object(more)) = (info, more) {
        info.extend(more);
    }
}
