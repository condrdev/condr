//! The Chats on screen (ADR 0115). Each has a watch of its own on its Device's connection,
//! opened again from where it was whenever the connection is made again, and what its
//! updates add up to is kept here, apart from the Companion's one lock: an answer's
//! Markdown is read on the connection's pump, never on the app's main thread.

use super::*;
use condr_core::chat::{
    ChatUpdate, Entry, EntryContent, EntryId, MAX_CHAT_BYTES, MAX_CHAT_IMAGE_BYTES,
    MAX_PASTED_TEXT_BYTES, MessageId, Origin, RequestAnswer, plain_text,
};
use condr_core::protocol::{
    AgentSwitch, AgentSwitchProgress, Caller, ChatActor, ChatChange, ChatFileQuery, ChatMessageRef,
    ChatOpen, ChatPageRequest, ChatPlace, ChatRequest as Ask, ChatRequestPartQuery, ChatSend,
    ChatWatch, ConversationOpen, ConversationQuery, Failure, decode_chat_request,
};
use condr_core::{AgentKind, WorkspaceId, absolute_path};

mod markdown;
mod past;
mod room;
mod rows;
mod switch;
mod views;

pub use markdown::*;
pub use past::{PastConversation, PastConversationFailure, PastConversations};
pub use switch::SwitchStep;
pub use views::*;

use room::Received;
pub(super) use room::Room;
use rows::RowContent;

const BY: Caller = Caller::app(Origin::Phone);

/// A Chat on screen, from [`Companion::open_chat`] until [`Self::leave`]. On its
/// [`Change::Chat`] the app takes what changed; the methods that return a `Result` wait for
/// the Device, so the app calls them off its main thread.
#[derive(uniffi::Object)]
pub struct Chat {
    shared: Arc<Shared>,
    address: String,
    room: Arc<Room>,
}

impl Device {
    /// Opens `room`'s watch from what it has, in place of the one before. A Server without
    /// Chats is never asked for one.
    fn open_watch(&mut self, room: &Room) {
        let mut content = room.lock();
        if let Some(id) = content.watch.take() {
            self.send(ClientMessage::Cancel { id });
        }
        if !self.takes_chats {
            drop(content);
            return room.end(NO_CHATS.to_owned());
        }
        content.ended = None;
        let position = content.position();
        content.watch = self.call(Ask::WatchChat(ChatWatch {
            pane: room.pane,
            position,
        }));
    }

    /// After every Bootstrap, as each watch is (ADR 0104).
    pub(super) fn reopen_chats(&mut self) {
        for room in self.chats.clone() {
            self.open_watch(&room);
        }
    }

    /// The Chat on screen, which is the one opened last.
    pub(super) fn chat_in_front(&self) -> Option<PaneId> {
        self.chats.last().map(|room| room.pane)
    }

    /// Says which Chat the person looks at, while the app is `active`: a terminal says so
    /// by its focus.
    pub(super) fn look(&mut self, active: bool) {
        let pane = self.chat_in_front().filter(|_| active);
        let (Some(server_id), Some(session_id)) = (self.model.server_id(), self.model.session_id())
        else {
            return;
        };
        if self.io.is_none() || !self.takes_chats || pane == self.looking {
            return;
        }
        self.looking = pane;
        self.send(ClientMessage::Looking {
            server_id,
            session_id,
            pane,
        });
    }
}

/// Whether a Server has Chats: its `Welcome` names their watch.
pub(super) fn has_chats(connection: &ClientConnection<RemoteStream>) -> bool {
    let watch = Ask::WatchChat(ChatWatch {
        pane: PaneId::from_u64(0),
        position: None,
    });
    connection.server_takes(watch.method())
}

impl Shared {
    /// Applies an update of a Chat's watch with no lock but the Chat's own, since a long
    /// one takes a while to read.
    pub(super) fn chat_updated(
        self: &Arc<Self>,
        state: MutexGuard<'_, State>,
        address: &str,
        watch: u64,
        outcome: Result<ChatUpdate, Failure>,
    ) {
        let rooms = state
            .devices
            .get(address)
            .map(|device| device.chats.clone());
        drop(state);
        let mut rooms = rooms.into_iter().flatten();
        let Some(room) = rooms.find(|room| room.lock().watch == Some(watch)) else {
            return;
        };
        let received = room.receive(watch, outcome);
        let mut state = self.lock();
        if let Some(device) = state.devices.get_mut(address) {
            match received {
                Received::Stale => return,
                Received::Applied => {}
                Received::Reopen => {
                    // Unless the connection ended meanwhile, or the Chat was left.
                    if room.lock().watch == Some(watch) {
                        device.open_watch(&room);
                    }
                }
                Received::Ended => device.send(ClientMessage::Cancel { id: watch }),
            }
        }
        state.mark(Change::Chat {
            address: address.to_owned(),
            pane: room.pane.as_u64(),
        });
        drop(state);
        self.wake.notify_one();
    }
}

impl State {
    /// Every open Chat of the Device shows whether it is up to date.
    pub(super) fn mark_chats(&mut self, address: &str) {
        let panes: Vec<PaneId> = self
            .devices
            .get(address)
            .map(|device| device.chats.iter().map(|room| room.pane).collect())
            .unwrap_or_default();
        for pane in panes {
            self.mark(Change::Chat {
                address: address.to_owned(),
                pane: pane.as_u64(),
            });
        }
    }
}

#[uniffi::export]
impl Companion {
    /// The Chat in `pane`, now on screen. It fills once its Device is connected and says
    /// what changed as [`Change::Chat`]; a Device whose Condr has no Chats refuses it.
    pub fn open_chat(&self, address: String, pane: u64) -> Result<Arc<Chat>, MobileError> {
        let room = Arc::new(Room::new(PaneId::from_u64(pane)));
        let mut state = self.shared.lock();
        let active = !state.inactive;
        let device = state
            .devices
            .get_mut(&address)
            .ok_or_else(|| MobileError::Invalid("no such device".into()))?;
        if device.status == DeviceStatus::Connected && !device.takes_chats {
            return Err(MobileError::ChatsUnsupported(NO_CHATS.into()));
        }
        device.chats.push(Arc::clone(&room));
        if device.io.is_some() {
            device.open_watch(&room);
            device.look(active);
        }
        device.model.mark_seen(room.pane);
        state.mark(Change::Chat {
            address: address.clone(),
            pane,
        });
        state.mark_device(&address);
        drop(state);
        self.shared.wake.notify_one();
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
            Ask::OpenChat(opening(
                ChatPlace::NewTab(WorkspaceId::from_u64(workspace)),
                agent_kind(&agent)?,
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

    /// A Turn's steps, by the id a row or [`ChatNow::turn`] gives.
    pub fn steps(&self, turn: String) -> Option<ChatSteps> {
        rows::steps(&self.room.lock().model, &turn)
    }

    pub fn step(&self, id: String) -> Option<ChatStepContent> {
        self.room.lock().step(&id)
    }

    /// Each change a Turn made to one of its [`ChatRowContent::Files`].
    pub fn changed_file(&self, turn: String, path: String) -> Vec<ChatDiff> {
        rows::changed_file(&self.room.lock().model, &turn, &path)
    }

    /// A row's text, for Copy and Select Text: an answer's as its Agent wrote it.
    pub fn text(&self, row: String) -> Option<String> {
        let content = self.room.lock();
        let entry = content.rows.iter().find(|own| own.id == row)?;
        let RowContent::Entry(id) = &entry.content else {
            return None;
        };
        match &content.model.entry(id)?.content {
            EntryContent::User(message) => Some(plain_text(&message.parts)),
            EntryContent::Answer { text } => Some(text.clone()),
            _ => None,
        }
    }

    /// Sends a message, which waits its turn while the Agent works, unless `steer` puts it
    /// into the Turn under way. One sent past a Request that waits queues and refuses
    /// nothing. If the connection ends before the answer it is sent once more after the
    /// phone has caught up, and the Server takes it once.
    pub fn send(&self, parts: Vec<ChatPart>, steer: bool) -> Result<ChatSent, MobileError> {
        let parts: Vec<_> = parts.into_iter().map(Into::into).collect();
        let id = MessageId::from_uuid(uuid::Uuid::now_v7());
        let mut cut_off = None;
        loop {
            let steer = steer && !self.room.lock().held();
            match self.ask_to_send(id, &parts, steer) {
                Err(error @ MobileError::Interrupted(_)) => cut_off = Some(error),
                // The connection that came after it has ended too.
                Err(MobileError::Connection(_)) if cut_off.is_some() => {}
                sent => return sent,
            }
            if !self.room.wait_caught_up()
                && let Some(error) = cut_off.take()
            {
                return Err(error);
            }
        }
    }

    /// Takes a message out of the queue and gives it back whole.
    pub fn take_back(&self, message: String) -> Result<Vec<ChatPart>, MobileError> {
        let message = self.message(&message)?;
        ask!(
            self.shared,
            &self.address,
            Ask::TakeBackChatMessage(message)
        )
        .map(|draft| parts(&draft.parts))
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

    /// Answers a Request. All but a refusal needs the whole of it to have been here. A
    /// reason its Agent cannot take follows as the next message.
    pub fn answer(&self, request: String, answer: ChatAnswer) -> Result<(), MobileError> {
        let request = EntryId::new(request);
        let mut follows = None;
        let (answer, refuses) = {
            let content = self.room.lock();
            match answer {
                ChatAnswer::Option { id } => {
                    let entry = content.model.entry(&request);
                    let refuses = entry.and_then(Entry::request).is_some_and(|request| {
                        request.options.iter().any(|option| {
                            use condr_core::chat::OptionMeaning::{DenyAlways, DenyOnce};
                            option.id == id && matches!(option.meaning, DenyOnce | DenyAlways)
                        })
                    });
                    (RequestAnswer::Option { id, reason: None }, refuses)
                }
                ChatAnswer::Deny { reason } => {
                    let mut reason = reason.filter(|reason| !reason.trim().is_empty());
                    if !content.model.offer().abilities.deny_reason {
                        follows = reason.take();
                    }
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
        )?;
        match follows {
            Some(text) => self.send(vec![ChatPart::Text { text }], false).map(drop),
            None => Ok(()),
        }
    }

    /// Fetches a Request that came cut; it then comes whole among
    /// [`ChatChanges::requests`].
    pub fn whole_request(&self, request: String) -> Result<(), MobileError> {
        let request = EntryId::new(request);
        let mut bytes = Vec::new();
        loop {
            let part = ask!(
                self.shared,
                &self.address,
                Ask::GetChatRequest(ChatRequestPartQuery {
                    pane: self.room.pane,
                    request: request.clone(),
                    offset: bytes.len() as u64,
                })
            )?;
            let nothing = part.data.is_empty();
            bytes.extend(part.data);
            if bytes.len() as u64 >= part.total {
                break;
            }
            if nothing || part.total > MAX_CHAT_BYTES as u64 {
                return Err(MobileError::Refused(
                    "The request did not come whole.".into(),
                ));
            }
        }
        let content = decode_chat_request(&bytes).map_err(MobileError::Refused)?;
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

    /// Brings the page before the first row, which comes as any change does.
    pub fn load_earlier(&self) -> Result<(), MobileError> {
        let Some((epoch, before)) = self.room.lock().first() else {
            return Ok(());
        };
        let page = ask!(
            self.shared,
            &self.address,
            Ask::GetChatEntries(ChatPageRequest {
                pane: self.room.pane,
                epoch,
                before,
            })
        )?;
        {
            let mut content = self.room.lock();
            // Another page, or another reading of the conversation, came meanwhile.
            if page.void || content.first() != Some((epoch, before)) {
                return Ok(());
            }
            content
                .model
                .prepend(page.entries, page.turns, page.earlier);
            content.regroup();
        }
        self.changed();
        Ok(())
    }

    /// The Workspace's files and folders that fit `query`, best first.
    pub fn search_files(&self, query: String) -> Result<Vec<ChatFile>, MobileError> {
        let found = ask!(
            self.shared,
            &self.address,
            Ask::SearchChatFiles(ChatFileQuery {
                pane: self.room.pane,
                query,
            })
        )?;
        Ok(found
            .into_iter()
            .map(|file| ChatFile {
                path: file.path.to_string(),
                folder: file.folder,
            })
            .collect())
    }

    /// Uploads an image as it is chosen, and returns the part of a message that names it.
    pub fn upload_image(
        &self,
        image: Vec<u8>,
        mime: String,
        name: Option<String>,
    ) -> Result<ChatPart, MobileError> {
        if image.len() > MAX_CHAT_IMAGE_BYTES {
            return Err(MobileError::Invalid("The image is over 16 MiB.".into()));
        }
        let id = uuid::Uuid::now_v7().to_string();
        let link = self.shared.stream_link(&self.address)?;
        condr_client::upload_chat_image(link.opener()?, self.room.pane, id.clone(), &image)?;
        Ok(ChatPart::Image {
            image: ChatImage {
                id,
                mime,
                name,
                bytes: image.len() as u64,
            },
        })
    }

    /// Uploads the file at `path` on this phone into the Workspace, and returns the part of
    /// a message that names it. Text [`chat_text_is_file`] says so of goes this way too.
    pub fn upload_file(&self, path: String) -> Result<ChatPart, MobileError> {
        let place = {
            let state = self.shared.lock();
            let session = state
                .devices
                .get(&self.address)
                .and_then(|device| device.model.session());
            session.and_then(|session| {
                let workspace = session.workspace_for_pane(self.room.pane)?;
                Some((workspace.id(), workspace.root_directory().to_path_buf()))
            })
        };
        let Some((workspace, root)) = place else {
            return Err(MobileError::Connection("Not connected.".into()));
        };
        let link = self.shared.stream_link(&self.address)?;
        let dropped = condr_client::drop_file(
            link.opener()?,
            path.as_ref(),
            workspace,
            &condr_client::TransferCancel::default(),
            |_, _| {},
        )?;
        Ok(ChatPart::File {
            path: absolute_path(&root, &dropped)
                .to_string_lossy()
                .into_owned(),
        })
    }

    /// An image's bytes in its own format; the app keeps what it has decoded.
    pub fn image(&self, id: String) -> Result<Vec<u8>, MobileError> {
        let link = self.shared.stream_link(&self.address)?;
        Ok(condr_client::fetch_chat_image(
            link.opener()?,
            self.room.pane,
            id,
        )?)
    }

    /// The Chat is no longer on screen: its watch ends, and with it this object's use.
    pub fn leave(&self) {
        let mut state = self.shared.lock();
        let active = !state.inactive;
        if let Some(device) = state.devices.get_mut(&self.address) {
            device.chats.retain(|room| !Arc::ptr_eq(room, &self.room));
            if let Some(id) = self.room.lock().watch.take() {
                device.send(ClientMessage::Cancel { id });
            }
            device.look(active);
        }
        self.room.leave();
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
            by: BY,
        })
    }

    fn ask_to_send(
        &self,
        id: MessageId,
        parts: &[condr_core::chat::MessagePart],
        steer: bool,
    ) -> Result<ChatSent, MobileError> {
        ask!(
            self.shared,
            &self.address,
            Ask::SendChatMessage(ChatSend {
                pane: self.room.pane,
                id,
                parts: parts.to_vec(),
                steer,
                by: BY,
            })
        )
        .map(Into::into)
    }

    fn nothing_changed(&self) -> ChatChange {
        ChatChange {
            pane: self.room.pane,
            agent: None,
            mode: None,
            model: None,
            effort: None,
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

pub(super) const NO_CHATS: &str = "This Device's Condr is too old for chats.";

/// A new conversation with `agent`.
pub(super) fn opening(place: ChatPlace, agent: AgentKind) -> ChatOpen {
    ChatOpen {
        place,
        agent,
        directory: None,
        conversation: None,
        here: false,
        trust_folder: false,
        name: None,
        by: BY,
    }
}

pub(super) fn agent_kind(id: &str) -> Result<AgentKind, MobileError> {
    AgentKind::parse_label(id).ok_or_else(|| MobileError::Invalid(format!("no Agent {id}")))
}
