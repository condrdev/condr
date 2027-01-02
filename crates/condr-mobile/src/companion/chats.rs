//! The Chats on screen (ADR 0115), each followed by a watch of its own ([`rooms`]): an
//! answer's Markdown is read on the connection's pump, never on the app's main thread.

use super::*;
use condr_client::chat::RequestParts;
use condr_core::chat::{
    ChatUpdate, Entry, EntryContent, EntryId, FAST_SPEED, MAX_PASTED_TEXT_BYTES, MessageId, Origin,
    QueuedMessage, RequestAnswer, STANDARD_SPEED, Sender, plain_text,
};
use condr_core::group::said_parts;
use condr_core::protocol::{
    Caller, ChatActor, ChatChange, ChatFork, ChatMessageRef, ChatOpen, ChatPlace,
    ChatRequest as Ask, ChatSend, ChatStepRef, ChatWatch, ConversationOpen, ConversationQuery,
    Failure, Handover, HandoverProgress,
};
use condr_core::{AgentKind, WorkspaceId};

mod content;
mod handover;
pub(super) mod markdown;
mod past;
mod rows;
pub(super) mod views;

pub use handover::HandoverStep;
pub use markdown::*;
pub use past::{PastConversation, PastConversationFailure, PastConversations};
pub use views::*;

pub(super) use content::Content;
use rows::RowContent;

pub(super) const BY: Caller = Caller::app(Origin::Phone);

/// A Chat on screen, from [`Companion::open_chat`] until [`Self::leave`]. On its
/// [`Change::Chat`] the app takes what changed; the methods that return a `Result` wait for
/// the Device, so the app calls them off its main thread.
#[derive(uniffi::Object)]
pub struct Chat {
    pub(super) shared: Arc<Shared>,
    pub(super) address: String,
    pub(super) room: Arc<Room<Content>>,
}

#[uniffi::export]
impl Companion {
    /// The Chat in `pane`, now on screen. It fills once its Device is connected and says
    /// what changed as [`Change::Chat`]; a Device whose Condr has no Chats refuses it.
    pub fn open_chat(&self, address: String, pane: u64) -> Result<Arc<Chat>, MobileError> {
        let room = self.shared.enter(&address, pane, true)?;
        Ok(Arc::new(Chat {
            shared: Arc::clone(&self.shared),
            address,
            room,
        }))
    }

    /// Opens a new Chat with `agent` in a Tab of its own, and returns its Pane.
    pub fn create_chat(
        &self,
        address: String,
        workspace: u64,
        agent: String,
    ) -> Result<u64, MobileError> {
        let opened = ask!(
            self.shared,
            &address,
            Ask::OpenChat(ChatOpen::new(
                ChatPlace::NewTab(WorkspaceId::from_u64(workspace)),
                agent_kind(&agent)?,
                BY,
            ))
        )?;
        Ok(opened.pane.as_u64())
    }
}

#[uniffi::export]
impl Chat {
    /// What changed since the last call, the first time everything.
    pub fn take(&self) -> ChatChanges {
        self.room.lock().take()
    }

    /// What a row of [`ChatRowContent::Steps`] has, by the row's id.
    pub fn steps(&self, row: String) -> Vec<ChatStep> {
        rows::steps(&self.room.lock().model, &row)
    }

    /// One step, whose page is brought first where it is on an earlier one.
    pub fn step(&self, id: String) -> Option<ChatStepContent> {
        loop {
            let page = {
                let content = self.room.lock();
                if let Some(step) = content.step(&id) {
                    return Some(step);
                }
                content.model.earlier_page(self.room.pane)?
            };
            self.load_earlier().ok()?;
            if self.room.lock().model.earlier_page(self.room.pane) == Some(page) {
                return None;
            }
        }
    }

    /// Each change a Turn made to one of its [`ChatRowContent::Files`].
    pub fn changed_file(&self, turn: String, path: String) -> Vec<ChatDiff> {
        rows::changed_file(&self.room.lock().model, &turn, &path)
    }

    /// A row's text, for Copy and Select Text: an answer's as its Agent wrote it.
    pub fn text(&self, row: String) -> Option<String> {
        let content = self.room.lock();
        let made = content.rows.iter().find(|made| made.id == row);
        if let RowContent::Made(ChatRowContent::Message { parts, .. }) = &made?.content {
            let parts: Vec<_> = parts.iter().cloned().map(Into::into).collect();
            return Some(plain_text(&parts));
        }
        match &content.model.entry(&rows::entry_of(&row)?)?.content {
            EntryContent::User(message) => Some(plain_text(&message.parts)),
            EntryContent::Answer { text } => Some(text.clone()),
            _ => None,
        }
    }

    /// Sends a message, which waits its turn while the Agent works, unless `steer` puts it
    /// into the Turn under way, or the one about to begin; the Server queues what can join
    /// neither. One sent past a Request that waits queues and refuses
    /// nothing. If the connection ends before the answer it is sent once more after the
    /// phone has caught up, and the Server takes it once.
    pub fn send(&self, parts: Vec<ChatPart>, steer: bool) -> Result<ChatSent, MobileError> {
        self.send_message(ChatSend {
            steer,
            ..self.new_message(parts)
        })
    }

    /// Sends a message in the place of `row`'s, whose [`ChatEditing`] says it can be: the
    /// Agent is interrupted and goes back, and what came after is gone. The conversation shows
    /// it there at once, and as it was if this fails. `end_others` ends what the Agent left
    /// running, which the person has seen ([`MobileError::OtherProcesses`]).
    /// [`MobileError::MessageGone`] says that the row's message has no place any more.
    pub fn send_edited(
        &self,
        row: String,
        parts: Vec<ChatPart>,
        end_others: bool,
    ) -> Result<ChatSent, MobileError> {
        let message = ChatSend {
            replaces: Some(entry_of(&row)?),
            end_others,
            ..self.new_message(parts)
        };
        self.room.lock().put_edited(Some(QueuedMessage {
            id: message.id,
            sender: Sender::user(Origin::Phone),
            parts: message.parts.clone(),
            cut: false,
            queued_at: 0,
            command: false,
            replaces: message.replaces.clone(),
        }));
        self.changed();
        let sent = self.send_message(message);
        if sent.is_err() {
            self.room.lock().put_edited(None);
            self.changed();
        }
        sent
    }

    /// Whether the Agent changed files after `row`'s message, which stay when it is edited.
    pub fn files_stay(&self, row: String) -> bool {
        let content = self.room.lock();
        rows::entry_of(&row).is_some_and(|id| content.model.changed_files_since(&id))
    }

    /// Opens another Chat, in a Tab of its own, that begins as this one up to `row`'s answer,
    /// and returns its Pane.
    pub fn fork(&self, row: String) -> Result<u64, MobileError> {
        let answer = entry_of(&row)?;
        let turn = {
            let content = self.room.lock();
            let entry = content.model.entry(&answer);
            entry.and_then(|entry| entry.turn.clone())
        };
        let turn = Some(turn.ok_or_else(|| MobileError::Invalid(format!("no Turn of {row}")))?);
        let pane = self.room.pane;
        let fork = ChatFork { pane, turn, by: BY };
        let opened = ask!(self.shared, &self.address, Ask::ForkChat(fork))?;
        Ok(opened.pane.as_u64())
    }

    /// Takes a message out of the queue and gives it back whole.
    pub fn take_back(&self, message: String) -> Result<Vec<ChatPart>, MobileError> {
        let message = self.message(&message)?;
        ask!(
            self.shared,
            &self.address,
            Ask::TakeBackChatMessage(message)
        )
        .map(|draft| parts(&said_parts(&draft.parts)))
    }

    /// Puts a queued message into the Turn under way.
    pub fn send_now(&self, message: String) -> Result<(), MobileError> {
        let message = self.message(&message)?;
        ask!(self.shared, &self.address, Ask::SteerChatMessage(message))
    }

    /// Sends an unconfirmed message once more.
    pub fn send_again(&self, message: String) -> Result<ChatSent, MobileError> {
        let message = self.message(&message)?;
        ask!(self.shared, &self.address, Ask::ResendChatMessage(message)).map(Into::into)
    }

    pub fn interrupt(&self) -> Result<(), MobileError> {
        ask!(self.shared, &self.address, Ask::InterruptChat(self.actor()))
    }

    /// Stops one subagent or background task, by its step, and returns once that is over.
    pub fn stop_step(&self, step: String) -> Result<(), MobileError> {
        let ChatActor { pane, by } = self.actor();
        let entry = EntryId::new(step);
        let step = ChatStepRef { pane, entry, by };
        ask!(self.shared, &self.address, Ask::StopChatStep(step))
    }

    /// Continue and Retry: after a Turn that was cut or failed, a start that failed, or a
    /// queue that is paused.
    pub fn go_on(&self) -> Result<(), MobileError> {
        ask!(self.shared, &self.address, Ask::ContinueChat(self.actor()))
    }

    /// Trusts the Chat's folder, whose hooks and MCP servers then run without asking.
    pub fn trust_folder(&self) -> Result<(), MobileError> {
        ask!(
            self.shared,
            &self.address,
            Ask::TrustChatFolder(self.actor())
        )
    }

    /// Answers a Request. All but a refusal needs the whole of it to have been here.
    pub fn answer(&self, request: String, answer: ChatAnswer) -> Result<(), MobileError> {
        let request = EntryId::new(request);
        let (answer, refuses) = {
            let content = self.room.lock();
            match answer {
                ChatAnswer::Option { id } => {
                    let entry = content.model.entry(&request);
                    let refuses = entry.and_then(Entry::request).is_some_and(|request| {
                        let mut options = request.options.iter();
                        options.any(|option| option.id == id && option.meaning.denies())
                    });
                    (RequestAnswer::Option { id, reason: None }, refuses)
                }
                ChatAnswer::Deny { reason } => {
                    let reason = reason.filter(|reason| !reason.trim().is_empty());
                    (RequestAnswer::Deny { reason }, true)
                }
                ChatAnswer::Answers { answers } => {
                    let answers = answers
                        .into_iter()
                        .map(|answer| (answer.question, answer.answers))
                        .collect();
                    (RequestAnswer::Answers(answers), false)
                }
            }
        };
        if !refuses {
            let content = self.room.lock();
            let entry = content.model.entry(&request);
            if entry.is_some_and(|entry| !content.is_whole(entry)) {
                return Err(MobileError::Invalid(
                    "The whole request is not here yet.".into(),
                ));
            }
        }
        ask!(
            self.shared,
            &self.address,
            Ask::AnswerChatRequest(condr_core::protocol::ChatAnswer {
                pane: self.room.pane,
                request,
                answer,
                by: BY,
            })
        )
    }

    /// Fetches a Request that came cut; it then comes whole among
    /// [`ChatChanges::requests`].
    pub fn whole_request(&self, request: String) -> Result<(), MobileError> {
        let request = EntryId::new(request);
        let mut parts = RequestParts::default();
        let content = loop {
            let next = parts.next(self.room.pane, request.clone());
            let part = ask!(self.shared, &self.address, Ask::GetChatRequest(next))?;
            if let Some(content) = parts.take(part).map_err(MobileError::Refused)? {
                break content;
            }
        };
        self.room.lock().put_whole(request, content);
        self.changed();
        Ok(())
    }

    /// Changes the Agent of a Chat with no message yet.
    pub fn set_agent(&self, agent: String) -> Result<(), MobileError> {
        self.set(ChatChange {
            agent: Some(agent_kind(&agent)?),
            ..self.nothing_changed()
        })
    }

    /// One of the offer's modes, by id, as are the model and the effort.
    pub fn set_mode(&self, mode: String) -> Result<(), MobileError> {
        self.set(ChatChange {
            mode: Some(mode),
            ..self.nothing_changed()
        })
    }

    pub fn set_model(&self, model: String) -> Result<(), MobileError> {
        self.set(ChatChange {
            model: Some(model),
            ..self.nothing_changed()
        })
    }

    pub fn set_effort(&self, effort: String) -> Result<(), MobileError> {
        self.set(ChatChange {
            effort: Some(effort),
            ..self.nothing_changed()
        })
    }

    /// Only with a model that has Fast mode.
    pub fn set_fast(&self, on: bool) -> Result<(), MobileError> {
        let speed = if on { FAST_SPEED } else { STANDARD_SPEED };
        self.set(ChatChange {
            speed: Some(speed.to_owned()),
            ..self.nothing_changed()
        })
    }

    pub fn set_ultracode(&self, on: bool) -> Result<(), MobileError> {
        self.set(ChatChange {
            ultracode: Some(on),
            ..self.nothing_changed()
        })
    }

    /// Brings the page before the first row, which comes as any change does.
    pub fn load_earlier(&self) -> Result<(), MobileError> {
        let Some(request) = self.room.lock().model.earlier_page(self.room.pane) else {
            return Ok(());
        };
        let page = ask!(self.shared, &self.address, Ask::GetChatEntries(request))?;
        {
            let mut content = self.room.lock();
            if !content.model.take_page(&request, page) {
                return Ok(());
            }
            content.regroup();
        }
        self.changed();
        Ok(())
    }

    /// The Workspace's files and folders that fit `query`, best first.
    pub fn search_files(&self, query: String) -> Result<Vec<ChatFile>, MobileError> {
        let pane = self.room.pane;
        self.shared.search_files(&self.address, pane, query)
    }

    /// Uploads an image as it is chosen, and returns the part of a message that names it.
    pub fn upload_image(
        &self,
        image: Vec<u8>,
        mime: String,
        name: Option<String>,
    ) -> Result<ChatPart, MobileError> {
        let pane = self.room.pane;
        self.shared
            .upload_image(&self.address, pane, image, mime, name)
    }

    /// Uploads the file at `path` on this phone into the Workspace, and returns the part of
    /// a message that names it. Text [`chat_text_is_file`] says so of goes this way too.
    pub fn upload_file(&self, path: String) -> Result<ChatPart, MobileError> {
        let pane = self.room.pane;
        self.shared.upload_file(&self.address, pane, &path)
    }

    /// An image's bytes in its own format; the app keeps what it has decoded.
    pub fn image(&self, id: String) -> Result<Vec<u8>, MobileError> {
        self.shared.image(&self.address, self.room.pane, id)
    }

    /// The Chat is no longer on screen: its watch ends, and with it this object's use.
    pub fn leave(&self) {
        self.shared.leave(&self.address, &self.room);
    }
}

impl Drop for Chat {
    fn drop(&mut self) {
        self.leave();
    }
}

impl Chat {
    fn actor(&self) -> ChatActor {
        ChatActor {
            pane: self.room.pane,
            by: BY,
        }
    }

    fn message(&self, id: &str) -> Result<ChatMessageRef, MobileError> {
        Ok(ChatMessageRef {
            pane: self.room.pane,
            id: id
                .parse()
                .map_err(|_| MobileError::Invalid(format!("no message {id}")))?,
        })
    }

    fn new_message(&self, parts: Vec<ChatPart>) -> ChatSend {
        let id = MessageId::from_uuid(uuid::Uuid::now_v7());
        let parts = parts.into_iter().map(Into::into).collect();
        ChatSend::new(self.room.pane, id, parts, BY)
    }

    fn ask_to_send(&self, message: ChatSend) -> Result<ChatSent, MobileError> {
        ask!(self.shared, &self.address, Ask::SendChatMessage(message)).map(Into::into)
    }

    fn send_message(&self, message: ChatSend) -> Result<ChatSent, MobileError> {
        self.shared.send_once_more(&self.room, || {
            let steer = message.steer && !self.room.lock().model.is_held();
            self.ask_to_send(ChatSend {
                steer,
                ..message.clone()
            })
        })
    }

    fn nothing_changed(&self) -> ChatChange {
        ChatChange {
            pane: self.room.pane,
            agent: None,
            mode: None,
            model: None,
            effort: None,
            speed: None,
            ultracode: None,
            by: BY,
        }
    }

    fn set(&self, change: ChatChange) -> Result<(), MobileError> {
        ask!(self.shared, &self.address, Ask::SetChat(change))
    }

    fn changed(&self) {
        self.shared.lock().mark(Change::Chat {
            address: self.address.clone(),
            pane: self.room.pane.as_u64(),
        });
        self.shared.wake.notify_one();
    }
}

/// Whether `text` is too long for a message, pasted text above all: it then goes as a file
/// (ADR 0115).
#[uniffi::export]
pub fn chat_text_is_file(text: String) -> bool {
    text.len() > MAX_PASTED_TEXT_BYTES
}

fn entry_of(row: &str) -> Result<EntryId, MobileError> {
    rows::entry_of(row).ok_or_else(|| MobileError::Invalid(format!("no message {row}")))
}

pub(super) const NO_CHATS: &str = "This Device's Condr is too old for chats.";

pub(super) fn agent_kind(id: &str) -> Result<AgentKind, MobileError> {
    AgentKind::parse_label(id).ok_or_else(|| MobileError::Invalid(format!("no Agent {id}")))
}
