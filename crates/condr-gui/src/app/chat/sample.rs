//! Chats made up for the tests and the screenshots.

#[cfg(target_os = "macos")]
use super::completion::Completes;
#[cfg(target_os = "macos")]
use super::composer::Composes;
use super::folds::Fold;
#[cfg(test)]
use super::rows::Row;
use super::view::ChatView;
#[cfg(target_os = "macos")]
use super::view::Sending;
use crate::app::{Condr, ConnectionKey};
use condr_core::chat::{
    ChatAbilities, ChatChoice, ChatCommand, ChatModel, ChatOffer, ChatPosition, ChatQueue,
    ChatState, ChatUpdate, ContextUse, Entry, EntryChange, EntryContent, EntryId, EntryStatus,
    FAST_SPEED, MessageId, MessagePart, OptionMeaning, RequestContent, RequestKind, RequestOption,
    RequestState, ToolCall, ToolCategory, Turn, TurnId, TurnOutcome, UserMessage,
};
use condr_core::protocol::SessionEvent;
#[cfg(target_os = "macos")]
use condr_core::protocol::{ChatFile, Failure};
use condr_core::{ChatContent, PaneContent, PaneId};
use gpui_kit::*;
use std::time::{SystemTime, UNIX_EPOCH};

/// The traits that do these are this module's own; the screenshots call them from outside.
#[cfg(target_os = "macos")]
impl ChatView {
    pub(in crate::app) fn files_found(
        &mut self,
        query: &str,
        files: Vec<ChatFile>,
        cx: &mut Context<Self>,
    ) {
        Completes::files_found(self, query, files, cx);
    }

    pub(in crate::app) fn insert_files(&mut self, paths: &[String], cx: &mut Context<Self>) {
        Composes::insert_files(self, paths, cx);
    }
}

/// What a Chat holds, built up in its order.
pub(in crate::app) struct Sample {
    pub(in crate::app) state: ChatState,
    pub(in crate::app) queue: ChatQueue,
    pub(in crate::app) offer: ChatOffer,
    pub(in crate::app) turns: Vec<Turn>,
    pub(in crate::app) entries: Vec<Entry>,
    pub(in crate::app) earlier: bool,
}

impl Sample {
    pub(in crate::app) fn new() -> Self {
        let choice = |id: &str, label: &str| ChatChoice {
            id: id.into(),
            label: label.into(),
            description: None,
        };
        let model = |id: &str, label: &str, takes_images| ChatModel {
            id: id.into(),
            label: label.into(),
            description: None,
            efforts: vec![
                choice("low", "Low"),
                choice("medium", "Medium"),
                choice("high", "High"),
                choice("xhigh", "Extra high"),
                choice("max", "Max"),
            ],
            speeds: Vec::from_iter((id == "opus").then(|| choice(FAST_SPEED, "Fast"))),
            takes_images,
        };
        let command = |name: &str, description: &str| ChatCommand {
            name: name.into(),
            description: Some(description.into()),
            hint: None,
        };
        Self {
            state: ChatState {
                phase: condr_core::chat::ChatPhase::Ready,
                mode: Some("default".into()),
                model: Some("opus".into()),
                effort: Some("high".into()),
                ..ChatState::default()
            },
            queue: ChatQueue::default(),
            offer: ChatOffer {
                abilities: ChatAbilities {
                    steer: true,
                    compact: true,
                    hand_over: true,
                    edit: true,
                    fork: true,
                    ultracode: true,
                    stop_steps: true,
                    ..ChatAbilities::default()
                },
                modes: vec![
                    choice("default", "Ask before edits"),
                    choice("acceptEdits", "Accept edits"),
                    choice("plan", "Plan mode"),
                ],
                models: vec![
                    model("opus", "Opus 5.6", true),
                    model("haiku", "Haiku 4.5", false),
                ],
                commands: vec![
                    command("compact", "Clear history but keep a summary in context"),
                    command("review", "Review a pull request"),
                    command("security-review", "Review the pending changes"),
                ],
            },
            turns: Vec::new(),
            entries: Vec::new(),
            earlier: false,
        }
    }

    /// Begins a Turn, which what is pushed next belongs to.
    pub(in crate::app) fn turn(&mut self, outcome: TurnOutcome, seconds: u64) -> &mut Turn {
        let id = TurnId::new(format!("turn-{}", self.turns.len() + 1));
        let running = outcome == TurnOutcome::Running;
        self.state.turn = running.then(|| id.clone());
        self.state.working = running;
        // One that runs is counted from now, a past one is the same in every picture.
        let start = if running {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
            now.as_millis() as u64 - seconds * 1000
        } else {
            1_790_000_000_000 + self.turns.len() as u64 * 600_000
        };
        self.turns.push(Turn {
            id,
            message: None,
            sender: None,
            started_at: Some(start),
            ended_at: (!running).then_some(start + seconds * 1000),
            outcome,
            detail: None,
            cut_by_restart: false,
        });
        self.turns.last_mut().expect("a Turn was pushed")
    }

    pub(in crate::app) fn push(&mut self, content: EntryContent) -> &mut Entry {
        self.state.empty = false;
        self.state.context = Some(ContextUse {
            used: 84_000,
            total: 200_000,
        });
        let order = self.entries.len() as i64 + 1;
        let turn = self.turns.last();
        self.entries.push(Entry {
            id: EntryId::new(format!("e{order}")),
            order,
            turn: turn.map(|turn| turn.id.clone()),
            parent: None,
            at: turn.and_then(|turn| turn.started_at),
            ended_at: None,
            status: EntryStatus::Completed,
            summary: String::new(),
            cut: None,
            content,
        });
        self.entries.last_mut().expect("an Entry was pushed")
    }

    pub(in crate::app) fn user(&mut self, text: &str) -> &mut Entry {
        self.push(EntryContent::User(UserMessage {
            id: Some(MessageId::from_u128(self.entries.len() as u128 + 1)),
            sender: None,
            parts: vec![MessagePart::Text(text.into())],
            steered: false,
            unconfirmed: false,
        }))
    }

    pub(in crate::app) fn answer(&mut self, text: &str) -> &mut Entry {
        self.push(EntryContent::Answer { text: text.into() })
    }

    pub(in crate::app) fn thought(&mut self, text: &str) -> &mut Entry {
        self.push(EntryContent::Thought { text: text.into() })
    }

    /// A tool call, which `with` fills in.
    pub(in crate::app) fn tool(
        &mut self,
        category: ToolCategory,
        title: &str,
        with: impl FnOnce(&mut ToolCall),
    ) -> &mut Entry {
        let mut tool = ToolCall {
            category,
            name: format!("{category:?}"),
            title: title.into(),
            input: title.into(),
            output: String::new(),
            diffs: Vec::new(),
            images: Vec::new(),
            exit_code: None,
        };
        with(&mut tool);
        self.push(EntryContent::Tool(tool))
    }

    /// A Request that waits, with the options its kind has.
    pub(in crate::app) fn request(&mut self, kind: RequestKind) -> &mut Entry {
        let option = |id: &str, meaning| RequestOption {
            id: id.into(),
            meaning,
            label: None,
            rule: None,
        };
        let options = match &kind {
            RequestKind::Permission { .. } => vec![
                option("allow", OptionMeaning::AllowOnce),
                option("deny", OptionMeaning::DenyOnce),
            ],
            RequestKind::PlanReview { .. } => vec![
                option("approve", OptionMeaning::AllowOnce),
                option("approve-edits", OptionMeaning::AllowWithEdits),
                option("keep", OptionMeaning::DenyOnce),
            ],
            _ => Vec::new(),
        };
        let id = self
            .push(EntryContent::Request(RequestContent {
                kind,
                options,
                blocking: true,
                state: RequestState::Waiting,
            }))
            .id
            .clone();
        self.state.requests.push(id);
        self.entries.last_mut().expect("a Request was pushed")
    }

    /// All of it, as a watch's first update.
    pub(in crate::app) fn update(&self) -> ChatUpdate {
        ChatUpdate {
            position: ChatPosition {
                epoch: 1,
                revision: 1,
            },
            replace: true,
            caught_up: true,
            state: Some(Box::new(self.state.clone())),
            queue: Some(self.queue.clone()),
            offer: Some(Box::new(self.offer.clone())),
            turns: self.turns.clone(),
            changes: self
                .entries
                .iter()
                .map(|entry| EntryChange::Put(Box::new(entry.clone())))
                .collect(),
            earlier: self.earlier,
        }
    }
}

impl Condr {
    /// Makes Pane `pane` a Chat in this Client's Session, and unwatched, whatever Chat it
    /// was before: the Server keeps its terminal there, and knows nothing of the Chat.
    pub(in crate::app) fn put_chat(
        &mut self,
        key: ConnectionKey,
        pane: PaneId,
        chat: ChatContent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chats.views.remove(&(key, pane));
        self.put_content(key, pane, PaneContent::Chat(chat), window, cx);
    }

    /// As `put_chat`, whatever holds Chats.
    pub(super) fn put_content(
        &mut self,
        key: ConnectionKey,
        pane: PaneId,
        content: PaneContent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let connection = self.connection_mut(key).expect("the Device is connected");
        connection.chats.supported = false;
        connection.groups.supported = false;
        connection.chats.drafts.remove(&pane);
        let mut session = connection.session().expect("it has a Session").clone();
        assert!(session.set_pane_content(pane, content));
        let zoomed_panes = connection.model.zoomed_panes().iter().copied().collect();
        connection
            .put_event(SessionEvent::LayoutChanged {
                snapshot: session.snapshot(),
                zoomed_panes,
            })
            .expect("the Session takes the layout");
        self.prune_dock_cache(key, cx);
        self.rebuild_dock(window, cx);
        cx.notify();
    }
}

impl ChatView {
    #[cfg(test)]
    pub(in crate::app) fn model(&self) -> &condr_client::chat::ChatModel {
        &self.model
    }

    /// Has the Server refuse to send what is written in a message's place.
    #[cfg(target_os = "macos")]
    pub(in crate::app) fn refuse_for_picture(
        &mut self,
        id: MessageId,
        failure: &Failure,
        cx: &mut Context<Self>,
    ) {
        self.sending.push(Sending {
            id,
            parts: self.composer.draft(cx),
            replaces: self.model.last_editable().map(|entry| entry.id.clone()),
            queued: false,
            answered: false,
        });
        self.unsent(id, failure, cx);
    }

    #[cfg(test)]
    pub(in crate::app) fn composer_text(&self, cx: &App) -> String {
        self.composer.input.read(cx).value().to_string()
    }

    /// How many messages the conversation shows, one that is sent among them.
    #[cfg(test)]
    pub(in crate::app) fn shown_messages(&self) -> usize {
        let message = |row: &&Row| matches!(row, Row::User(_) | Row::Sending(_));
        self.rows.iter().filter(message).count()
    }

    /// How often a text was taken in, a new one or a grown one.
    #[cfg(test)]
    pub(in crate::app) fn texts_built(&self) -> usize {
        self.texts.built
    }

    /// Opens or closes a row as a click on it does.
    #[cfg(test)]
    pub(in crate::app) fn toggle_step(&mut self, id: &str, open: bool, cx: &mut Context<Self>) {
        self.toggle(Fold::Step(EntryId::new(id)), open, cx);
    }

    /// Has the rows `steps` open, and in those the steps `parts`.
    #[cfg(target_os = "macos")]
    pub(in crate::app) fn open_for_picture(
        &mut self,
        steps: &[&str],
        parts: &[&str],
        cx: &mut Context<Self>,
    ) {
        for id in steps {
            self.folds.set(Fold::Step(EntryId::new(*id)), true);
        }
        for id in parts {
            self.folds.set(Fold::Part(EntryId::new(*id)), true);
        }
        self.sync_rows();
        cx.notify();
    }

    /// Has the picture for the image `id` here, as if it had been fetched.
    #[cfg(any(test, target_os = "macos"))]
    pub(in crate::app) fn put_image(&mut self, id: &str, file: Vec<u8>, cx: &mut Context<Self>) {
        let Ok(prepared) = super::images::prepare(file) else {
            panic!("the picture can be opened");
        };
        self.images.put(
            id.into(),
            std::sync::Arc::new(prepared.file),
            prepared.thumb,
            cx,
        );
    }
}

/// A permission request for a command, for the call `call`.
pub(in crate::app) fn permission(title: &str, input: &str, call: Option<EntryId>) -> RequestKind {
    RequestKind::Permission {
        category: ToolCategory::Run,
        tool: "Bash".into(),
        title: title.into(),
        reason: None,
        input: input.into(),
        diffs: Vec::new(),
        call,
    }
}
