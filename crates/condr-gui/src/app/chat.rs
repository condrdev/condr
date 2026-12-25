//! A Chat in its Pane (ADR 0115): the glue between a Device's Chats (`device`, which sends
//! and watches), the view of each Chat on screen (`view`, which draws only its own), and the
//! rest of the app.

mod aside;
mod completion;
mod composer;
mod device;
mod entries;
mod foot;
mod images;
mod pages;
mod pickers;
mod questions;
mod requests;
mod rows;
#[cfg(all(feature = "test-support", any(test, target_os = "macos")))]
pub(super) mod sample;
mod steps;
mod texts;
mod view;

use self::composer::Picture;
pub(super) use self::device::{BY, DeviceChats};
pub(super) use self::entries::{Tone, problem_box};
use self::texts::Places;
use self::view::ChatFacts;
pub(super) use self::view::ChatView;
use super::settings::{SettingPlace, SettingsPageId, SettingsTarget};
use super::*;
use condr_core::AgentState;
use condr_core::chat::{EntryId, MessagePart};
use condr_core::protocol::{Answer, ChatRequest, ChatSend, Failure};

/// The Chats this Client has shown, one view for each.
#[derive(Default)]
pub(super) struct ChatsState {
    pub(super) views: HashMap<(ConnectionKey, PaneId), Entity<ChatView>>,
}

impl Condr {
    pub(super) fn chat_view(&self, key: ConnectionKey, pane: PaneId) -> Option<&Entity<ChatView>> {
        self.chats.views.get(&(key, pane))
    }

    /// What a Chat's view knows of the Session; `None` once the Pane is no Chat.
    fn chat_facts(&self, key: ConnectionKey, pane_id: PaneId) -> Option<ChatFacts> {
        let connection = self.connection(key)?;
        let session = connection.session()?;
        let workspace = session.workspace_for_pane(pane_id)?;
        let chat = session.pane(pane_id)?.chat()?;
        let on_path = connection.agents.on_path.as_ref();
        Some(ChatFacts {
            agent: chat.agent,
            workspace: workspace.id(),
            directory: chat.directory.to_string_lossy().into_owned(),
            root: workspace.root_directory().to_path_buf(),
            places: Places::new(workspace.root_directory(), &chat.directory),
            // One not known to be missing can be chosen; the Server says so if it is.
            agents: AgentKind::ALL
                .iter()
                .copied()
                .filter(|agent| agent.chat().is_some())
                .map(|agent| {
                    (
                        agent,
                        on_path.is_none_or(|on_path| on_path.contains(&agent)),
                    )
                })
                .collect(),
            started: connection.chat_begun(pane_id, chat),
            connected: connection.status == ConnectionStatus::Connected,
            working: connection
                .model
                .agents()
                .get(&pane_id)
                .is_some_and(|agent| agent.state == AgentState::Working),
            code_font_size: self.code_font_size,
        })
    }

    /// The Chats of `key` that a window shows.
    fn chats_on_screen(&self, key: ConnectionKey) -> HashSet<PaneId> {
        let Some(session) = self.connection(key).and_then(ServerConnection::session) else {
            return HashSet::new();
        };
        self.windows
            .iter()
            .flat_map(|view| self.panes_shown(view))
            .filter(|(shown, _)| *shown == key)
            .map(|(_, pane)| pane)
            .filter(|pane| {
                session
                    .pane(*pane)
                    .is_some_and(|pane| pane.chat().is_some())
            })
            .collect()
    }

    /// The Panes `view`'s window draws: its Tab's, or the one of Tasks mode.
    fn panes_shown(&self, view: &WindowView) -> Vec<(ConnectionKey, PaneId)> {
        if self.in_tasks_mode(view) {
            return view.tasks.dock.iter().map(|dock| dock.pane).collect();
        }
        view.dock_surface
            .and_then(|key| Some((key.connection_key, self.dock_surfaces.get(&key)?)))
            .into_iter()
            .flat_map(|(key, surface)| surface.pane_ids.iter().map(move |pane| (key, *pane)))
            .collect()
    }

    /// Has a view for each Chat `window` draws, and each Chat on any window's screen
    /// watched; called with every change of what a window shows.
    pub(super) fn sync_chats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let owner = cx.weak_entity();
        for (key, pane) in self.panes_shown(self.window_view(window)) {
            let Some(facts) = self.chat_facts(key, pane) else {
                continue;
            };
            if let Some(view) = self.chats.views.get(&(key, pane)) {
                view.update(cx, |view, cx| view.present(window, cx));
                continue;
            }
            let draft = self
                .connection(key)
                .and_then(|connection| connection.chats.drafts.get(&pane).cloned())
                .unwrap_or_default();
            let owner = owner.clone();
            let view = cx.new(|cx| ChatView::new(owner, key, pane, facts, draft, window, cx));
            self.chats.views.insert((key, pane), view);
        }
        let keys: Vec<_> = self
            .connections
            .iter()
            .map(|connection| connection.key)
            .collect();
        for key in keys {
            let shown = self.chats_on_screen(key);
            if let Some(connection) = self.connection_mut(key) {
                connection.chats.watch(&mut connection.outbox, shown);
            }
        }
    }

    /// Lets go of the Chats of `key` that closed.
    pub(super) fn prune_chats(&mut self, key: ConnectionKey) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let Some(session) = connection.model.session() else {
            return;
        };
        let (mut open, mut panes) = (HashSet::new(), HashSet::new());
        for pane in session
            .workspaces()
            .iter()
            .flat_map(Workspace::tabs)
            .flat_map(Tab::panes)
        {
            panes.insert(pane.id());
            if pane.chat().is_some() {
                open.insert(pane.id());
            }
        }
        connection.chats.retain(&open, &panes);
        connection.switches.retain(&panes);
        self.chats
            .views
            .retain(|(connection, pane), _| *connection != key || open.contains(pane));
    }

    /// Lets go of every Chat of `key`: the Device is gone, or has another Server.
    pub(super) fn forget_chats(&mut self, key: ConnectionKey) {
        self.chats
            .views
            .retain(|(connection, _), _| *connection != key);
        if let Some(connection) = self.connection_mut(key) {
            connection.chats.retain(&HashSet::new(), &HashSet::new());
            connection.switches.retain(&HashSet::new());
        }
    }

    /// The answer to a Chat Call, or an update of a Chat's watch. Only that Chat's view is
    /// drawn again.
    pub(super) fn chat_answered(
        &mut self,
        key: ConnectionKey,
        answer: Answer,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self
            .connections
            .iter_mut()
            .find(|connection| connection.key == key)
        else {
            return;
        };
        let view = |pane: PaneId| self.chats.views.get(&(key, pane)).cloned();
        match answer {
            Answer::WatchChat {
                id,
                request,
                outcome,
            } => {
                let pane = request.pane;
                if !connection.chats.watch_answered(pane, id, &outcome) {
                    return;
                }
                let Some(view) = view(pane) else {
                    return;
                };
                match outcome {
                    Ok(update) => {
                        let (taken, changed) = view.update(cx, |view, cx| {
                            let before = view.asks_without_waiting();
                            let taken = view.updated(update, cx);
                            (taken, view.asks_without_waiting() != before)
                        });
                        // The header's switch hangs on it, which is not the view's to draw.
                        if changed {
                            cx.notify();
                        }
                        if taken.is_err() {
                            connection
                                .chats
                                .watch_again(&mut connection.outbox, pane, true);
                        }
                    }
                    Err(failure) => {
                        view.update(cx, |view, cx| view.watch_ended(failure.message, cx));
                    }
                }
            }
            Answer::GetChatEntries {
                request, outcome, ..
            } => {
                if let Some(view) = view(request.pane) {
                    let page = outcome.map_err(|failure| failure.message);
                    view.update(cx, |view, cx| view.earlier_page(request, page, cx));
                }
            }
            Answer::SendChatMessage {
                request, outcome, ..
            } => {
                connection.chats.sent(request.id);
                let view = view(request.pane);
                match outcome {
                    Ok(_) => {
                        if let Some(view) = view {
                            view.update(cx, |view, cx| view.sent(request.id, cx));
                        }
                    }
                    Err(failure) => {
                        if let Some(view) = view {
                            view.update(cx, |view, cx| view.unsent(request.id, cx));
                        }
                        self.report_error(failure.message, cx);
                    }
                }
            }
            Answer::TakeBackChatMessage {
                request, outcome, ..
            } => match outcome {
                Ok(draft) => {
                    if let Some(view) = view(request.pane) {
                        view.update(cx, |view, cx| view.taken_back(draft.parts, cx));
                    }
                }
                Err(failure) => self.report_error(failure.message, cx),
            },
            Answer::GetChatRequest {
                request, outcome, ..
            } => {
                let (pane, id) = (request.pane, request.request.clone());
                let whole = connection
                    .chats
                    .request_part(&mut connection.outbox, request, outcome);
                if let (Some(whole), Some(view)) = (whole, view(pane)) {
                    view.update(cx, |view, cx| view.request_whole(id, whole, cx));
                }
            }
            Answer::AnswerChatRequest {
                request,
                outcome: Err(failure),
                ..
            } => {
                if let Some(view) = view(request.pane) {
                    view.update(cx, |view, cx| view.not_answered(&request.request, cx));
                }
                self.report_error(failure.message, cx);
            }
            // One that cannot search lists nothing; what is typed stands as text.
            Answer::SearchChatFiles {
                request,
                outcome: Ok(files),
                ..
            } => {
                if let Some(view) = view(request.pane) {
                    view.update(cx, |view, cx| view.files_found(&request.query, files, cx));
                }
            }
            Answer::SteerChatMessage { outcome, .. } => self.chat_done(outcome, cx),
            Answer::ResendChatMessage { outcome, .. } => {
                self.chat_done(outcome.map(|_| ()), cx);
            }
            Answer::InterruptChat { outcome, .. } => self.chat_done(outcome, cx),
            Answer::ContinueChat { outcome, .. } => self.chat_done(outcome, cx),
            Answer::TrustChatFolder { outcome, .. } => self.chat_done(outcome, cx),
            Answer::SetChat { outcome, .. } => self.chat_done(outcome, cx),
            _ => {}
        }
    }

    /// What was asked shows in the Chat; what was refused, in a toast.
    fn chat_done(&mut self, outcome: Result<(), Failure>, cx: &mut Context<Self>) {
        if let Err(failure) = outcome {
            self.report_error(failure.message, cx);
        }
    }

    /// Sends a Chat Call; whether it went.
    fn ask_chat(&mut self, key: ConnectionKey, request: ChatRequest) -> bool {
        self.connection_mut(key)
            .is_some_and(|connection| connection.outbox.call(request).is_some())
    }

    fn send_chat_message(&mut self, key: ConnectionKey, message: ChatSend) {
        if let Some(connection) = self.connection_mut(key) {
            connection.chats.send(&mut connection.outbox, message);
        }
    }

    fn fetch_chat_request(&mut self, key: ConnectionKey, pane: PaneId, request: EntryId) {
        if let Some(connection) = self.connection_mut(key) {
            connection
                .chats
                .fetch_request(&mut connection.outbox, pane, request);
        }
    }

    fn watch_chat_again(&mut self, key: ConnectionKey, pane: PaneId) {
        if let Some(connection) = self.connection_mut(key) {
            connection
                .chats
                .watch_again(&mut connection.outbox, pane, false);
        }
    }

    /// Keeps what is written in a Chat, for the next run too.
    fn keep_chat_draft(
        &mut self,
        key: ConnectionKey,
        pane: PaneId,
        draft: Vec<MessagePart>,
        cx: &mut Context<Self>,
    ) {
        if let Some(connection) = self.connection_mut(key) {
            if draft.is_empty() {
                connection.chats.drafts.remove(&pane);
            } else {
                connection.chats.drafts.insert(pane, draft);
            }
            self.schedule_state_save(cx);
        }
    }

    /// A Client that says which Chat it looks at has its Done seen and gets no push about it.
    pub(super) fn look_at_chat(&mut self, focused: Option<(ConnectionKey, PaneId)>) {
        let looked = focused.filter(|slot| self.chats.views.contains_key(slot));
        for connection in &mut self.connections {
            let pane = looked
                .filter(|(key, _)| *key == connection.key)
                .map(|(_, pane)| pane);
            connection.chats.look(&connection.outbox, pane);
        }
    }

    /// The Chat with the keyboard in `window`.
    pub(super) fn focused_chat(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<(ConnectionKey, PaneId)> {
        self.chats
            .views
            .iter()
            .find(|(_, view)| view.read(cx).has_focus(window, cx))
            .map(|(slot, _)| *slot)
    }

    /// Names files of the Device in what is being written; whether `pane` is a Chat.
    pub(super) fn insert_in_chat(
        &mut self,
        key: ConnectionKey,
        pane: PaneId,
        paths: &[String],
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(view) = self.chat_view(key, pane) else {
            return false;
        };
        view.update(cx, |view, cx| view.insert_files(paths, cx));
        true
    }

    /// Takes the images among files dropped on a Chat, which go into its message; the
    /// others are named by their paths, as in a terminal.
    pub(super) fn attach_dropped_images(
        &mut self,
        key: ConnectionKey,
        pane: PaneId,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Vec<PathBuf> {
        let Some(view) = self.chat_view(key, pane) else {
            return paths;
        };
        view.update(cx, |view, cx| {
            let (images, others): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| {
                path.file_name()
                    .and_then(std::ffi::OsStr::to_str)
                    .is_some_and(|name| condr_core::is_image(RelativePath::new(name)))
            });
            for image in images {
                view.attach(Picture::File(image), cx);
            }
            others
        })
    }

    /// A terminal beside a Chat whose Agent has to be installed or signed in by hand.
    fn open_terminal_beside(&mut self, key: ConnectionKey, pane_id: PaneId) {
        self.send_layout_to(
            key,
            LayoutCommand::SplitPane {
                pane_id,
                direction: SplitDirection::Horizontal,
                focus: true,
            },
        );
    }

    /// Looks for an update that knows what this build does not, where it is shown.
    fn show_updates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.check_for_updates_now(cx);
        self.open_settings_at(
            Some(SettingsTarget::Setting(
                SettingsPageId::About,
                SettingPlace::update_status(),
            )),
            window,
            cx,
        );
    }
}
