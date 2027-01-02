//! A Chat in its Pane (ADR 0115): the glue between a Device's Chats (`device`, which sends
//! and watches), the view of each Chat on screen (`view`, which draws only its own), and the
//! rest of the app.

mod aside;
mod back;
mod completion;
mod composer;
mod device;
mod entries;
mod folds;
mod foot;
pub(super) mod group;
mod host;
mod image_strip;
mod image_viewer;
mod images;
mod pages;
pub(super) mod pickers;
mod questions;
mod requests;
mod reveal;
mod rows;
#[cfg(all(feature = "test-support", any(test, target_os = "macos")))]
pub(super) mod sample;
mod scroll;
mod steps;
mod texts;
mod view;
mod watches;

use self::completion::Completes as _;
pub(super) use self::composer::DefaultSend;
use self::composer::{Composes as _, Picture};
pub(super) use self::device::{BY, DeviceChats};
pub(super) use self::group::{DeviceGroups, GroupView};
use self::host::Host;
use self::texts::Places;
use self::view::ChatFacts;
pub(super) use self::view::ChatView;
use super::settings::{SettingPlace, SettingsPageId, SettingsTarget};
use super::*;
use condr_client::chat::Received;
use condr_core::chat::{ChatUpdate, EntryId, MessagePart};
use condr_core::group::said_parts;
use condr_core::protocol::{
    ChatAnswer, ChatDraft, ChatFileQuery, ChatFiles, ChatMessageRef, ChatOpened, ChatPage,
    ChatPageRequest, ChatRequest, ChatRequestPart, ChatRequestPartQuery, ChatSend, ChatSent,
    Failure,
};

/// The Chats and the group chats this Client has shown, one view for each.
#[derive(Default)]
pub(super) struct ChatsState {
    pub(super) views: HashMap<(ConnectionKey, PaneId), Entity<ChatView>>,
    groups: HashMap<(ConnectionKey, PaneId), Entity<GroupView>>,
}

impl Condr {
    pub(super) fn set_default_send(&mut self, send: DefaultSend, cx: &mut Context<Self>) {
        self.default_send = send;
        self.save_default_send(cx);
        cx.notify();
    }

    pub(super) fn chat_view(&self, key: ConnectionKey, pane: PaneId) -> Option<&Entity<ChatView>> {
        self.chats.views.get(&(key, pane))
    }

    /// What a Chat's view knows of the Session; `None` once the Pane is no Chat.
    fn chat_facts(&self, key: ConnectionKey, pane_id: PaneId) -> Option<ChatFacts> {
        let connection = self.connection(key)?;
        let session = connection.session()?;
        let workspace = session.workspace_for_pane(pane_id)?;
        let chat = session.pane(pane_id)?.chat()?;
        Some(ChatFacts {
            agent: chat.agent,
            group: session.group_of(pane_id).map(|(group, _)| group.id()),
            member: session
                .group_of(pane_id)
                .map(|(_, member)| member.name.clone()),
            workspace: workspace.id(),
            directory: chat.directory.to_string_lossy().into_owned(),
            root: workspace.root_directory().to_path_buf(),
            places: Places::new(workspace.root_directory(), &chat.directory),
            agents: connection.agents.with_a_chat(),
            started: connection.chat_begun(pane_id, chat),
            connected: connection.status == ConnectionStatus::Connected,
            fonts: self.fonts.clone(),
            default_send: self.default_send,
            led_to: self.focus_chat_leads_to(key, pane_id),
        })
    }

    /// The Chats of `key` that a window shows, and the group chats.
    fn chats_on_screen(&self, key: ConnectionKey, cx: &App) -> (HashSet<PaneId>, HashSet<PaneId>) {
        let Some(session) = self.connection(key).and_then(ServerConnection::session) else {
            return Default::default();
        };
        let shown = self.windows.iter().flat_map(|view| self.panes_shown(view));
        let shown = shown.filter(|(shown, _)| *shown == key);
        let (mut chats, mut groups) = (HashSet::new(), HashSet::new());
        for pane in shown.filter_map(|(_, pane)| session.pane(pane)) {
            if pane.chat().is_some() {
                chats.insert(pane.id());
            } else if pane.group().is_some() {
                groups.insert(pane.id());
            }
        }
        chats.extend(self.chats_in_groups(key, &groups, cx));
        (chats, groups)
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

    /// What is written in the Chat or group chat of `pane` and not sent.
    fn chat_draft(&self, key: ConnectionKey, pane: PaneId) -> Vec<MessagePart> {
        self.connection(key)
            .and_then(|connection| connection.chats.drafts.get(&pane).cloned())
            .unwrap_or_default()
    }

    /// The view of the Chat in `pane`, for `window`; `None` if it holds none.
    fn present_chat(
        &mut self,
        key: ConnectionKey,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<ChatView>> {
        let facts = self.chat_facts(key, pane)?;
        if let Some(view) = self.chat_view(key, pane).cloned() {
            view.update(cx, |view, cx| view.present(window, cx));
            return Some(view);
        }
        let (owner, draft) = (cx.weak_entity(), self.chat_draft(key, pane));
        let view = cx.new(|cx| ChatView::new(owner, key, pane, facts, draft, window, cx));
        self.chats.views.insert((key, pane), view.clone());
        Some(view)
    }

    /// Has a view for each Chat and group chat `window` draws, and each on any window's
    /// screen watched; called with every change of what a window shows.
    pub(super) fn sync_chats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (key, pane) in self.panes_shown(self.window_view(window)) {
            if self.present_chat(key, pane, window, cx).is_none() {
                self.present_group(key, pane, window, cx);
            }
        }
        let keys: Vec<_> = self
            .connections
            .iter()
            .map(|connection| connection.key)
            .collect();
        for key in keys {
            let (chats, groups) = self.chats_on_screen(key, cx);
            if let Some(connection) = self.connection_mut(key) {
                connection.chats.watch(&mut connection.outbox, chats);
                connection.groups.watch(&mut connection.outbox, groups);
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
        let (mut open, mut groups) = (HashSet::new(), HashSet::new());
        let mut panes = HashSet::new();
        for pane in session
            .workspaces()
            .iter()
            .flat_map(Workspace::tabs)
            .flat_map(Tab::all_panes)
        {
            panes.insert(pane.id());
            if pane.chat().is_some() {
                open.insert(pane.id());
            } else if pane.group().is_some() {
                groups.insert(pane.id());
            }
        }
        connection.chats.retain(&open, &panes);
        connection.groups.retain(&groups);
        connection.handovers.retain(&panes);
        connection.switches.retain(&panes);
        self.chats
            .views
            .retain(|(connection, pane), _| *connection != key || open.contains(pane));
        self.chats
            .groups
            .retain(|(connection, pane), _| *connection != key || groups.contains(pane));
    }

    /// Lets go of every Chat of `key`: the Device is gone, or has another Server.
    pub(super) fn forget_chats(&mut self, key: ConnectionKey) {
        self.chats
            .views
            .retain(|(connection, _), _| *connection != key);
        self.chats
            .groups
            .retain(|(connection, _), _| *connection != key);
        if let Some(connection) = self.connection_mut(key) {
            connection.chats.retain(&HashSet::new(), &HashSet::new());
            connection.groups.retain(&HashSet::new());
            connection.handovers.retain(&HashSet::new());
            connection.switches.retain(&HashSet::new());
        }
    }

    // What the Server answers. Only that Chat's view is drawn again.

    /// An update of a Chat's watch, or its end.
    pub(super) fn chat_updated(
        &mut self,
        key: ConnectionKey,
        id: u64,
        pane: PaneId,
        outcome: Result<ChatUpdate, Failure>,
        cx: &mut Context<Self>,
    ) {
        let view = self.chat_view(key, pane).cloned();
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let Some(view) = view.filter(|_| connection.chats.is_watch(pane, id)) else {
            return;
        };
        let (received, position) = view.update(cx, |view, cx| view.received(outcome, cx));
        let chats = &mut connection.chats;
        chats.stands_at(pane, position);
        match received {
            Received::Applied(_) => {}
            Received::Reopen => chats.watch_again(&mut connection.outbox, pane),
            Received::Ended(_) => chats.watch_ended(&connection.outbox, pane),
        }
    }

    pub(super) fn chat_page_answered(
        &mut self,
        key: ConnectionKey,
        request: ChatPageRequest,
        outcome: Result<ChatPage, Failure>,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = self.chat_view(key, request.pane) {
            let page = outcome.map_err(|failure| failure.message);
            view.update(cx, |view, cx| view.earlier_page(request, page, cx));
        }
    }

    pub(super) fn chat_message_answered(
        &mut self,
        key: ConnectionKey,
        message: ChatSend,
        outcome: Result<ChatSent, Failure>,
        cx: &mut Context<Self>,
    ) {
        if let Some(connection) = self.connection_mut(key) {
            connection.chats.sent(message.id);
        }
        let refused = outcome.err();
        let view = self.chat_view(key, message.pane);
        let asks = view.is_some_and(|view| {
            view.update(cx, |view, cx| match &refused {
                None => {
                    view.sent(message.id, cx);
                    false
                }
                Some(failure) => view.unsent(message.id, failure, cx),
            })
        });
        let refused = refused.filter(|_| !asks);
        self.chat_done(refused.map_or(Ok(()), Err), cx);
    }

    /// Another Chat begins as one did, in a Tab of its own.
    pub(super) fn chat_forked(
        &mut self,
        key: ConnectionKey,
        outcome: Result<ChatOpened, Failure>,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(opened) => self.show_opened(key, opened, cx),
            Err(failure) => self.report_error(failure.message, cx),
        }
    }

    pub(super) fn chat_message_taken_back(
        &mut self,
        key: ConnectionKey,
        ChatMessageRef { pane, id }: ChatMessageRef,
        outcome: Result<ChatDraft, Failure>,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(draft) => {
                if let Some(view) = self.chat_view(key, pane) {
                    view.update(cx, |view, cx| {
                        view.taken_back(id, said_parts(&draft.parts), cx)
                    });
                }
            }
            Err(failure) => self.report_error(failure.message, cx),
        }
    }

    pub(super) fn chat_request_part_answered(
        &mut self,
        key: ConnectionKey,
        request: ChatRequestPartQuery,
        outcome: Result<ChatRequestPart, Failure>,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let (pane, id) = (request.pane, request.request.clone());
        let whole = connection
            .chats
            .request_part(&mut connection.outbox, request, outcome);
        if let (Some(whole), Some(view)) = (whole, self.chat_view(key, pane)) {
            view.update(cx, |view, cx| view.request_whole(id, whole, cx));
        }
    }

    pub(super) fn chat_request_answered(
        &mut self,
        key: ConnectionKey,
        answer: ChatAnswer,
        outcome: Result<(), Failure>,
        cx: &mut Context<Self>,
    ) {
        if outcome.is_err()
            && let Some(view) = self.chat_view(key, answer.pane)
        {
            view.update(cx, |view, cx| view.not_answered(&answer.request, cx));
        }
        self.chat_done(outcome, cx);
    }

    /// One that cannot search lists nothing; what is typed stands as text.
    pub(super) fn chat_files_answered(
        &mut self,
        key: ConnectionKey,
        search: ChatFileQuery,
        outcome: Result<ChatFiles, Failure>,
        cx: &mut Context<Self>,
    ) {
        let Ok(files) = outcome else {
            return;
        };
        if let Some(view) = self.chat_view(key, search.pane) {
            view.update(cx, |view, cx| view.files_found(&search.query, files, cx));
        } else if let Some(view) = self.group_view(key, search.pane) {
            view.update(cx, |view, cx| view.files_found(&search.query, files, cx));
        }
    }

    /// What was asked shows in the Chat; what was refused, in a toast.
    pub(super) fn chat_done(&mut self, outcome: Result<(), Failure>, cx: &mut Context<Self>) {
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
            connection.chats.watch_again(&mut connection.outbox, pane);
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
        let looked = focused.filter(|slot| {
            self.chats.views.contains_key(slot) || self.chats.groups.contains_key(slot)
        });
        for connection in &mut self.connections {
            let pane = looked
                .filter(|(key, _)| *key == connection.key)
                .map(|(_, pane)| pane);
            connection.chats.look(&connection.outbox, pane);
        }
    }

    /// The Chat with the keyboard in `window`, or the group chat with it in any of its
    /// Members' Chats.
    pub(super) fn focused_chat(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<(ConnectionKey, PaneId)> {
        let mut groups = self.chats.groups.iter();
        let group = groups.find(|(_, view)| view.read(cx).has_focus(window, cx));
        let chat = || {
            let mut chats = self.chats.views.iter();
            let chat = chats.find(|(_, view)| view.read(cx).has_focus(window, cx));
            chat.map(|(slot, _)| *slot)
        };
        group.map(|(slot, _)| *slot).or_else(chat)
    }

    /// The Pane that Focus Chat gives the keyboard in the window of `view`: in Tasks mode the
    /// selected card's, else a Chat of the shown Tab, the focused Pane's or the one that had
    /// it last, and without one there the focused Pane.
    fn chat_to_focus(&self, view: &WindowView) -> Option<(ConnectionKey, PaneId)> {
        if self.in_tasks_mode(view) {
            let selected = view.tasks.selection?;
            return Some((selected.key, selected.pane_id));
        }
        let focused = if view.handle == self.last_active {
            self.focused_pane()
        } else {
            self.view_focused_pane(view)
        };
        let (key, session, _, tab_id) = self.presented_in(view)?;
        let tab = session.tab(tab_id)?;
        let is_chat = |pane: &PaneId| {
            let pane = session.pane(*pane);
            pane.is_some_and(|pane| pane.chat().is_some() || pane.group().is_some())
        };
        let chat = focused
            .into_iter()
            .chain(tab.focus_history().iter().rev().copied())
            .chain(tab.panes().iter().map(|pane| pane.id()))
            .find(is_chat);
        Some((key, chat.or(focused)?))
    }

    /// Whether Focus Chat gives the keyboard to `pane` in some window.
    fn focus_chat_leads_to(&self, key: ConnectionKey, pane: PaneId) -> bool {
        let mut views = self.windows.iter();
        views.any(|view| self.chat_to_focus(view) == Some((key, pane)))
    }

    /// Gives the keyboard to the Chat `chat_to_focus` says.
    pub(super) fn focus_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.window_view(window);
        if self.in_tasks_mode(view) {
            return self.focus_selected_card(window, cx);
        }
        let Some((key, pane_id)) = self.chat_to_focus(view) else {
            return;
        };
        let zoomed = self.connection(key).and_then(|connection| {
            let tab = connection.session()?.tab_for_pane(pane_id)?;
            connection.zoomed_pane(tab)
        });
        if zoomed.is_some_and(|zoomed| zoomed != pane_id) {
            // It is hidden, and takes the zoom to be seen.
            self.send_layout_to(key, LayoutCommand::TogglePaneZoom { pane_id });
        }
        self.select_pane_as(key, pane_id, true, window, cx);
    }

    /// Names files of the Device in what is being written; whether `pane` is a Chat.
    pub(super) fn insert_in_chat(
        &mut self,
        key: ConnectionKey,
        pane: PaneId,
        paths: &[String],
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(view) = self.chat_view(key, pane) {
            view.update(cx, |view, cx| view.insert_files(paths, cx));
        } else if let Some(view) = self.group_view(key, pane) {
            view.update(cx, |view, cx| view.insert_files(paths, cx));
        } else {
            return false;
        }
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
        let is_image = |path: &PathBuf| {
            path.file_name()
                .and_then(std::ffi::OsStr::to_str)
                .is_some_and(|name| condr_core::is_image(RelativePath::new(name)))
        };
        fn attach<H: Host>(view: &Entity<H>, images: Vec<PathBuf>, cx: &mut App) {
            view.update(cx, |view, cx| {
                for image in images {
                    view.attach(Picture::File(image), cx);
                }
            });
        }
        let (images, others) = paths.into_iter().partition(is_image);
        if let Some(view) = self.chat_view(key, pane) {
            attach(view, images, cx);
        } else if let Some(view) = self.group_view(key, pane) {
            attach(view, images, cx);
        } else {
            return [images, others].concat();
        }
        others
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
