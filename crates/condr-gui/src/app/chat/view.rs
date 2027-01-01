//! One Chat as its Pane shows it (ADR 0115): what the watch brought, and how this Client
//! looks at it, what is unfolded, where it is scrolled and what is being written. It is a
//! view of its own that Condr notifies only when something of this Chat changed, so its new
//! text draws nothing else again, and nothing else draws it.

use super::composer::{Composer, Composes as _, DefaultSend};
use super::device::BY;
use super::folds::Folds;
use super::host::Host;
use super::images::ChatImages;
use super::questions::Questions;
use super::reveal::Reveal;
use super::rows::{Row, difference, rows};
use super::texts::{Places, Texts};
use crate::app::settings::{FontSetting, Fonts};
use crate::app::{Condr, ConnectionKey};
use crate::widgets::spinner::spinner;
use condr_client::chat::{ChatChanges, ChatModel, Received};
use condr_core::chat::{
    ChatCommand, ChatHistory, ChatPosition, ChatUpdate, EntryChange, EntryContent, EntryId,
    MessageId, MessagePart, RequestContent, RequestKind, Turn, TurnOutcome,
};
use condr_core::protocol::{ChatPage, ChatPageRequest, ChatRequest, ChatSend, Failure, kind};
use condr_core::{AgentKind, PaneId, WorkspaceId};
use gpui_kit::base::TextSelection;
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use relative_path::RelativePathBuf;
use rust_i18n::t;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a conversation may take to come back before the Chat says so: one that is there
/// sooner would only flash.
const RESTORING_AFTER: Duration = Duration::from_millis(200);

/// The widest the conversation runs, in rems.
pub(super) const COLUMN: f32 = 47.;
/// How far beyond the window rows are built, which is also how early an earlier page is
/// asked for.
const OVERDRAW: Pixels = px(400.);
/// Below this width the Pane is narrow: less at the sides, wider messages. At the default
/// text size, as larger text needs more.
const NARROW: Pixels = px(480.);

/// What the view knows of the Session and its Device, looked up again whenever Condr says
/// something changed. Elsewhere the view does not read Condr, which may be updating it.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct ChatFacts {
    pub(in crate::app) agent: AgentKind,
    pub(in crate::app) workspace: WorkspaceId,
    /// The Chat's directory, as the Device names it.
    pub(in crate::app) directory: String,
    /// The Workspace's directory, which is where a file dropped here ends up under.
    pub(in crate::app) root: PathBuf,
    pub(super) places: Places,
    /// The Agents that can have a Chat, and whether the Device has their CLI.
    pub(in crate::app) agents: Vec<(AgentKind, bool)>,
    /// It has a conversation, so an empty view of it is one still on its way.
    pub(in crate::app) started: bool,
    pub(in crate::app) connected: bool,
    /// What its rows' heights go by.
    pub(in crate::app) fonts: Fonts,
    pub(in crate::app) default_send: DefaultSend,
}

/// A message on its way.
pub(super) struct Sending {
    pub(super) id: MessageId,
    pub(super) parts: Vec<MessagePart>,
    /// The message whose place it takes.
    pub(super) replaces: Option<EntryId>,
    /// It goes to the queue, since a Turn runs, rather than into the conversation.
    pub(super) queued: bool,
    /// The Server has it; the watch shows it next.
    pub(super) answered: bool,
}

pub(in crate::app) struct ChatView {
    pub(super) owner: WeakEntity<Condr>,
    pub(super) key: ConnectionKey,
    pub(super) pane: PaneId,
    pub(super) facts: ChatFacts,
    pub(super) model: ChatModel,
    pub(super) texts: Texts,
    pub(super) images: ChatImages,
    pub(super) rows: Vec<Row>,
    pub(super) list: ListState,
    pub(super) folds: Folds,
    /// Text is selected, so the conversation stays where it is.
    held: bool,
    /// The first Entry here when an earlier page was asked for.
    loading: Option<i64>,
    /// Why the earlier page did not come, until it is asked for again.
    pub(in crate::app) earlier_failed: Option<SharedString>,
    pub(super) sending: Vec<Sending>,
    /// The queued messages asked for back that were to take the place of others, with those.
    pub(super) taking_back: HashMap<MessageId, EntryId>,
    /// The Requests answered here, until the Server says so.
    pub(super) answering: HashSet<EntryId>,
    /// The Requests that came cut, as fetched, or why they cannot be.
    pub(super) whole: HashMap<EntryId, Result<RequestContent, SharedString>>,
    /// Why the Server ended the watch.
    pub(super) watch_failed: Option<SharedString>,
    pub(super) composer: Composer,
    pub(super) questions: Option<Questions>,
    pub(super) width: Pixels,
    pub(super) window: AnyWindowHandle,
    _focus: [Subscription; 2],
    pub(super) focus_handle: FocusHandle,
    /// [`Self::shows_page`], as it was drawn last.
    on_page: bool,
    /// Draws the time a Turn has run each second.
    clock: Option<Task<()>>,
    /// Waits, and then says, that the conversation is being restored.
    restoring: Option<Task<()>>,
    pub(in crate::app) says_restoring: bool,
    /// The rows built since the last look, for the tests that count them.
    #[cfg(feature = "test-support")]
    pub(in crate::app) rows_built: Vec<usize>,
    /// How often all rows were made again.
    #[cfg(feature = "test-support")]
    pub(in crate::app) rows_made: usize,
    #[cfg(feature = "test-support")]
    pub(in crate::app) renders: usize,
}

impl Focusable for ChatView {
    /// What the keyboard goes to: the question in the composer's place, the composer, or the
    /// Pane itself while neither is there.
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.shows_page() {
            return self.focus_handle.clone();
        }
        match self
            .questions
            .as_ref()
            .filter(|_| self.composer.edit.is_none())
        {
            Some(questions) => questions.focus_handle(cx),
            None => self.composer.input.focus_handle(cx),
        }
    }
}

impl Host for ChatView {
    fn owner(&self) -> &WeakEntity<Condr> {
        &self.owner
    }

    fn key(&self) -> ConnectionKey {
        self.key
    }

    fn pane(&self) -> PaneId {
        self.pane
    }

    fn workspace(&self) -> WorkspaceId {
        self.facts.workspace
    }

    fn root(&self) -> &Path {
        &self.facts.root
    }

    fn composer(&self) -> &Composer {
        &self.composer
    }

    fn composer_mut(&mut self) -> &mut Composer {
        &mut self.composer
    }

    fn images(&self) -> &ChatImages {
        &self.images
    }

    fn images_mut(&mut self) -> &mut ChatImages {
        &mut self.images
    }

    fn submit(&mut self, other: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.send_written(other, window, cx);
    }

    fn commands(&self) -> Vec<ChatCommand> {
        self.own_commands()
    }

    fn take_command(
        &mut self,
        name: String,
        rest: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open_menu_for(&name, window, cx) {
            let input = &self.composer.input;
            input.update(cx, |input, cx| input.set_value(rest, window, cx));
        }
    }
}

impl ChatView {
    pub(super) fn new(
        owner: WeakEntity<Condr>,
        key: ConnectionKey,
        pane: PaneId,
        facts: ChatFacts,
        draft: Vec<MessagePart>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = ListState::new(0, ListAlignment::Top, OVERDRAW);
        list.set_follow_mode(FollowMode::Tail);
        let view = cx.weak_entity();
        // A long answer is read off the UI thread; its row's height counts once it is.
        list.set_item_measurement_readiness(move |ix, cx| {
            view.upgrade().is_none_or(|view| {
                let view = view.read(cx);
                view.rows
                    .get(ix)
                    .is_none_or(|row| !row.entries().iter().any(|id| view.texts.is_parsing(id, cx)))
            })
        });
        cx.on_release(|this, cx| this.images.release(cx)).detach();
        if let Some(owner) = owner.upgrade() {
            cx.observe(&owner, |this, owner, cx| {
                let facts = owner.read(cx).chat_facts(this.key, this.pane);
                if let Some(facts) = facts.filter(|facts| *facts != this.facts) {
                    if this.facts.connected && !facts.connected {
                        this.disconnected();
                    }
                    if this.facts.fonts != facts.fonts {
                        this.list.remeasure();
                    }
                    this.facts = facts;
                    cx.notify();
                }
            })
            .detach();
        }
        let focus_handle = cx.focus_handle();
        Self {
            composer: Composer::new(draft, window, cx),
            owner,
            key,
            pane,
            facts,
            model: ChatModel::default(),
            texts: Texts::default(),
            images: ChatImages::default(),
            rows: Vec::new(),
            list,
            folds: Folds::default(),
            held: false,
            loading: None,
            earlier_failed: None,
            sending: Vec::new(),
            taking_back: HashMap::new(),
            answering: HashSet::new(),
            whole: HashMap::new(),
            watch_failed: None,
            questions: None,
            width: px(0.),
            window: window.window_handle(),
            _focus: watch_focus(&focus_handle, window, cx),
            on_page: false,
            focus_handle,
            clock: None,
            restoring: None,
            says_restoring: false,
            #[cfg(feature = "test-support")]
            rows_built: Vec::new(),
            #[cfg(feature = "test-support")]
            rows_made: 0,
            #[cfg(feature = "test-support")]
            renders: 0,
        }
    }

    /// The Pane is on screen in `window`.
    pub(super) fn present(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.window != window.window_handle() {
            self.window = window.window_handle();
            self.composer.move_to(window, cx);
            self.questions = None;
            self._focus = watch_focus(&self.focus_handle, window, cx);
            cx.notify();
        }
    }

    /// A page has the composer's place, or nothing can be written in it.
    fn shows_page(&self) -> bool {
        self.model.problem_page().is_some() || !self.model.can_write()
    }

    /// The keyboard goes on from the composer to a page in its place, and back.
    fn sync_page_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.shows_page();
        if std::mem::replace(&mut self.on_page, page) == page {
            return;
        }
        let input = self.composer.input.focus_handle(cx);
        if self.has_focus(window, cx) || input.is_focused(window) {
            let focus = self.focus_handle(cx);
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
    }

    /// The keyboard is somewhere in this Chat.
    pub(super) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.window == window.window_handle() && self.focus_handle.contains_focused(window, cx)
    }

    /// Takes in what the watch answered, and says where the next one goes on from.
    pub(in crate::app) fn received(
        &mut self,
        outcome: Result<ChatUpdate, Failure>,
        cx: &mut Context<Self>,
    ) -> (Received, Option<ChatPosition>) {
        let puts = outcome.as_ref().is_ok_and(|update| {
            let mut changes = update.changes.iter();
            changes.any(|change| matches!(change, EntryChange::Put(_)))
        });
        let before = (
            self.model.state().history.clone(),
            self.replaced().cloned(),
            self.sending.len(),
        );
        let received = self.model.receive(outcome);
        match &received {
            Received::Applied(changes) => {
                self.updated(changes, puts, before, cx);
            }
            Received::Reopen => {}
            Received::Ended(reason) => {
                self.watch_failed = Some(reason.clone().into());
                cx.notify();
            }
        }
        (received, self.model.position())
    }

    fn updated(
        &mut self,
        changes: &ChatChanges,
        puts: bool,
        (history, replaced, sending): (ChatHistory, Option<EntryId>, usize),
        cx: &mut Context<Self>,
    ) {
        self.watch_failed = None;
        for id in &changes.entries {
            if let Some(text) = self.model.entry(id).and_then(|entry| entry.growing_text()) {
                self.texts.grown(id, text, cx);
            }
        }
        if changes.replaced {
            self.loading = None;
            self.earlier_failed = None;
            let model = &self.model;
            self.texts.retain(|entry| model.entry(entry).is_some());
        }
        if changes.state || changes.replaced {
            let waiting = &self.model.state().requests;
            self.answering.retain(|id| waiting.contains(id));
            self.whole.retain(|id, _| waiting.contains(id));
        }
        self.settle_sending();
        // Text grows within its row, and the rest of the state has none.
        if changes.replaced
            || puts
            || !changes.turns.is_empty()
            || self.model.state().history != history
            || self.replaced() != replaced.as_ref()
            || self.sending.len() != sending
        {
            self.sync_rows();
        }
        if puts || changes.replaced {
            self.sync_edit();
        }
        if changes.replaced {
            self.list.remeasure_items(0..self.rows.len());
        } else {
            for id in &changes.entries {
                if let Some(ix) = self.rows.iter().rposition(|row| row.entries().contains(id)) {
                    self.list.remeasure_items(ix..ix + 1);
                }
            }
        }
        self.sync_clock(cx);
        self.sync_restoring(cx);
        cx.notify();
    }

    /// The connection is gone; what is here stays.
    fn disconnected(&mut self) {
        self.model.disconnected();
        self.images.disconnected();
        self.loading = None;
        self.earlier_failed = None;
        self.answering.clear();
    }

    /// The Server did not take the answer to a Request, which can be answered again.
    pub(super) fn not_answered(&mut self, id: &EntryId, cx: &mut Context<Self>) {
        self.answering.remove(id);
        self.list.remeasure();
        cx.notify();
    }

    /// Lets go of the messages the watch shows by now.
    fn settle_sending(&mut self) {
        let model = &self.model;
        self.sending
            .retain(|sending| !sending.answered && !is_shown(model, sending.id));
    }

    pub(super) fn make_rows(&self) -> Vec<Row> {
        let shown = self.sending.iter().filter(|sending| !sending.queued);
        let replacing = self.model.replacing().map(|message| message.id);
        let sending = shown.map(|sending| sending.id).chain(replacing);
        let sending: Vec<MessageId> = sending.collect();
        rows(&self.model, &self.folds, self.replaced(), &sending)
    }

    /// Makes the rows again and hands the list where they differ.
    pub(super) fn sync_rows(&mut self) {
        #[cfg(feature = "test-support")]
        {
            self.rows_made += 1;
        }
        let mut new = self.make_rows();
        new.retain(|row| self.is_drawn(row));
        if let Some((range, count)) = difference(&self.rows, &new) {
            let mut top = self.list.logical_scroll_top();
            let held = range.contains(&top.item_ix) && !self.list.is_following_tail();
            self.list.splice(range, count);
            // The list goes to the first row of what was replaced; the one at the top may
            // still be there.
            let entries = self.rows.get(top.item_ix).map(Row::entries);
            if held
                && let Some(entries) = entries.filter(|entries| !entries.is_empty())
                && let Some(ix) = new.iter().position(|row| row.entries() == entries)
            {
                top.item_ix = ix;
                self.list.scroll_to(top);
            }
        }
        self.rows = new;
    }

    fn sync_clock(&mut self, cx: &mut Context<Self>) {
        if self.running_turn().is_none() {
            self.clock = None;
        } else if self.clock.is_none() {
            self.clock = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            }));
        }
    }

    /// Its conversation, freed while its Agent was idle or never read, is on its way.
    fn is_restoring(&self) -> bool {
        self.model.state().history == ChatHistory::Loading
            && self.model.problem().is_none()
            && self.watch_failed.is_none()
    }

    fn sync_restoring(&mut self, cx: &mut Context<Self>) {
        if !self.is_restoring() {
            self.restoring = None;
            self.says_restoring = false;
        } else if self.restoring.is_none() {
            self.restoring = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(RESTORING_AFTER).await;
                let _ = this.update(cx, |this, cx| {
                    this.says_restoring = true;
                    cx.notify();
                });
            }));
        }
    }

    pub(super) fn running_turn(&self) -> Option<&Turn> {
        self.model
            .state()
            .turn
            .as_ref()
            .and_then(|id| self.model.turn(id))
            .filter(|turn| turn.outcome == TurnOutcome::Running)
    }

    /// What it asked can be answered or passed over, and its Turn has ended.
    pub(in crate::app) fn asks_without_waiting(&self) -> bool {
        !self.model.state().requests.is_empty()
            && self.running_turn().is_none()
            && !self.model.is_held()
    }

    /// A Request as the person sees it: fetched whole when it came cut. `None` while that is
    /// on its way.
    pub(super) fn request(&self, id: &EntryId) -> Option<Result<&RequestContent, SharedString>> {
        let entry = self.model.entry(id)?;
        if entry.cut.is_none() {
            return entry.request().map(Ok);
        }
        match self.whole.get(id)? {
            Ok(request) => Some(Ok(request)),
            Err(reason) => Some(Err(reason.clone())),
        }
    }

    /// A Request arrived whole, or cannot.
    pub(super) fn request_whole(
        &mut self,
        id: EntryId,
        request: Result<RequestContent, String>,
        cx: &mut Context<Self>,
    ) {
        self.whole.insert(id, request.map_err(SharedString::from));
        self.list.remeasure();
        cx.notify();
    }

    /// The oldest Request what is written answers: a permission or a plan. A question has
    /// a form of its own.
    pub(super) fn refused_by_text(&self) -> Option<(&EntryId, &RequestKind)> {
        self.model
            .state()
            .requests
            .iter()
            .filter(|id| !self.answering.contains(*id))
            .find_map(|id| {
                let kind = &self.model.entry(id)?.request()?.kind;
                matches!(
                    kind,
                    RequestKind::Permission { .. } | RequestKind::PlanReview { .. }
                )
                .then_some((id, kind))
            })
    }

    /// Sends `parts` as a message, shown at once.
    pub(super) fn send(&mut self, parts: Vec<MessagePart>, steer: bool, cx: &mut Context<Self>) {
        let id = MessageId::from_uuid(uuid::Uuid::now_v7());
        let message = ChatSend {
            steer,
            ..ChatSend::new(self.pane, id, parts, BY)
        };
        self.send_message(message, cx);
    }

    pub(super) fn send_message(&mut self, message: ChatSend, cx: &mut Context<Self>) {
        // The first message fixes the Agent, which a new Chat gets from now on.
        let fixed = self.is_empty().then_some(self.facts.agent);
        let busy = self.model.state().working || !self.model.queue().messages.is_empty();
        self.sending.push(Sending {
            id: message.id,
            parts: message.parts.clone(),
            replaces: message.replaces.clone(),
            queued: busy && !(message.steer && self.model.steers()) && message.replaces.is_none(),
            answered: false,
        });
        let key = self.key;
        let _ = self.owner.update(cx, |app, cx| {
            if fixed.is_some() && app.remembered.chat_agent != fixed {
                app.remember(cx, |state| state.chat_agent = fixed);
            }
            app.send_chat_message(key, message)
        });
        self.sync_rows();
        self.follow(cx);
    }

    /// The Server took the message `id`.
    pub(super) fn sent(&mut self, id: MessageId, cx: &mut Context<Self>) {
        for sending in &mut self.sending {
            sending.answered |= sending.id == id;
        }
        self.settle_shown(id);
        cx.notify();
    }

    fn settle_shown(&mut self, id: MessageId) {
        // Kept until the watch has moved on, unless it already shows it.
        if is_shown(&self.model, id) {
            self.sending.retain(|sending| sending.id != id);
            self.sync_rows();
        }
    }

    /// The Server refused the message `id`, which goes back to the composer. Says whether the
    /// person is asked about it.
    pub(super) fn unsent(
        &mut self,
        id: MessageId,
        failure: &Failure,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(ix) = self.sending.iter().position(|sending| sending.id == id) else {
            return false;
        };
        let sending = self.sending.remove(ix);
        // One whose place is gone can only go at the end, and another that is edited by now
        // is not written over.
        let goes_back = !failure.is(kind::MESSAGE_NOT_FOUND) && !self.composer.edits();
        let place = sending.replaces.filter(|_| goes_back);
        let asks = place.is_some() && failure.is(kind::OTHER_PROCESSES);
        self.back_to_composer(place, sending.parts, cx);
        if asks {
            let others = failure.details.get("processes").cloned();
            self.confirm_edit(others.unwrap_or_default(), cx);
        }
        self.sync_rows();
        asks
    }

    /// A queued message the person took back.
    pub(in crate::app) fn taken_back(
        &mut self,
        id: MessageId,
        parts: Vec<MessagePart>,
        cx: &mut Context<Self>,
    ) {
        let place = self.taking_back.remove(&id);
        self.back_to_composer(place, parts, cx);
    }

    fn back_to_composer(
        &mut self,
        place: Option<EntryId>,
        parts: Vec<MessagePart>,
        cx: &mut Context<Self>,
    ) {
        if let Some(message) = place {
            return self.edit(message, parts, cx);
        }
        self.composer.give_back(parts);
        self.draft_changed(cx);
        cx.notify();
    }

    /// Asks for the page before the first Entry here, once.
    fn load_earlier(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.model.earlier_page(self.pane) else {
            return;
        };
        if self.loading == Some(page.before) || self.earlier_failed.is_some() {
            return;
        }
        if self.ask(ChatRequest::GetChatEntries(page), cx) {
            self.loading = Some(page.before);
        }
    }

    /// Asks again for the page that did not come.
    pub(super) fn retry_earlier(&mut self, cx: &mut Context<Self>) {
        self.earlier_failed = None;
        self.list.remeasure_items(0..1);
        cx.notify();
    }

    /// An earlier page, put before what is here without moving it.
    pub(super) fn earlier_page(
        &mut self,
        request: ChatPageRequest,
        page: Result<ChatPage, String>,
        cx: &mut Context<Self>,
    ) {
        if self.loading != Some(request.before) {
            return;
        }
        let page = match page {
            Ok(page) => page,
            Err(reason) => {
                self.loading = None;
                self.earlier_failed = Some(reason.into());
                self.list.remeasure_items(0..1);
                cx.notify();
                return;
            }
        };
        if !self.model.take_page(&request, page) {
            return;
        }
        self.loading = None;
        let top = self.list.logical_scroll_top();
        let before = self.rows.len();
        self.sync_rows();
        // The row that asked for it is still the first; what stood below it is what the
        // person was reading.
        if top.item_ix == 0 && !self.list.is_following_tail() {
            self.list.scroll_to(ListOffset {
                item_ix: (self.rows.len() + 1).saturating_sub(before),
                offset_in_item: px(0.),
            });
        }
        cx.notify();
    }

    /// Goes to the end and stays there as it grows.
    pub(super) fn follow(&mut self, cx: &mut Context<Self>) {
        self.held = false;
        self.list.set_follow_mode(FollowMode::Tail);
        cx.notify();
    }

    /// The conversation stays put while text in it is selected, whatever is added.
    fn hold_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = TextSelection::has_selection(window, cx);
        if held == self.held {
            return;
        }
        self.held = held;
        if held {
            self.list.set_follow_mode(FollowMode::Normal);
        } else {
            let top = self.list.logical_scroll_top();
            self.list.set_follow_mode(FollowMode::Tail);
            // Where it is; the list follows on from here if that is the end.
            self.list.scroll_to(top);
        }
    }

    /// How much larger the text is than by default.
    pub(super) fn scale(&self) -> f32 {
        self.facts.fonts.interface.size / FontSetting::DEFAULT_SIZE
    }

    pub(super) fn is_narrow(&self) -> bool {
        self.width < NARROW * self.scale()
    }

    /// The space at either side: the least that keeps clear of the Kit's scrollbar.
    pub(super) fn gutter(&self) -> Pixels {
        if self.is_narrow() { px(16.) } else { px(22.) }
    }

    /// The space at the right that the card of to-dos and subagents takes, if it is there.
    fn aside_margin(&self, window: &Window) -> Option<Pixels> {
        self.has_aside().then(|| {
            // Centred as without it; it only moves left as far as the card needs.
            super::aside::margin(window).max((self.width - window.rem_size() * COLUMN) / 2.)
        })
    }

    /// How wide the conversation's column is, in rems.
    pub(super) fn column_width(&self, window: &Window) -> f32 {
        let gutter = self.gutter();
        let right = self.aside_margin(window).unwrap_or(gutter);
        ((self.width - gutter - right) / window.rem_size()).min(COLUMN)
    }

    /// `child` in the conversation's column.
    pub(super) fn column(&self, child: impl IntoElement, window: &Window) -> Div {
        let gutter = self.gutter();
        let aside = self.aside_margin(window);
        h_flex()
            .w_full()
            .items_start()
            .px(gutter)
            .map(|this| match aside {
                Some(margin) => this.justify_end().pr(margin),
                None => this.justify_center(),
            })
            .child(div().w_full().min_w_0().max_w(rems(COLUMN)).child(child))
    }

    fn render_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(ix).cloned() else {
            return div().into_any_element();
        };
        #[cfg(feature = "test-support")]
        self.rows_built.push(ix);
        let gap = gap(ix.checked_sub(1).and_then(|ix| self.rows.get(ix)), &row);
        let last = ix + 1 == self.rows.len();
        let shown = self.row_shown(&row);
        let row = match row {
            Row::Earlier => {
                if self.model.has_earlier() {
                    self.load_earlier(cx);
                }
                self.render_earlier(cx)
            }
            Row::HistoryNote => self.render_history_note(cx),
            Row::User(id) => self.render_user(&id, window, cx),
            Row::Sending(id) => self.render_sending(id, window, cx),
            Row::Answer { id, depth, last } => self.render_answer(&id, depth, last, cx),
            Row::Step {
                entries,
                depth,
                open,
                at_work,
                told,
            } => self.render_step(&entries, depth, open, at_work, told, window, cx),
            Row::Request { id, open } => self.render_request(&id, open, window, cx),
            Row::Marker(id) => self.render_marker(&id, cx),
            Row::Unknown(id) => self.render_unknown(&id, cx),
            Row::Files { turn, files } => self.render_files(&turn, &files, cx),
            Row::Outcome {
                turn,
                goes_on,
                marker,
            } => self.render_outcome(&turn, goes_on, marker.as_ref(), cx),
            Row::Running(turn) => self.render_running(&turn, cx),
        };
        let row = self
            .column(row, window)
            .pt(rems(gap))
            .when(last, |this| this.pb(rems(1.5)))
            .when(self.is_left_behind(ix), |this| this.opacity(0.4));
        match shown {
            Some(shown) => {
                let key = self.rows[ix].entries().first().map_or("", EntryId::as_str);
                let id = SharedString::from(format!("chat-row-{key}"));
                Reveal::new(id, shown, row).into_any_element()
            }
            None => row.into_any_element(),
        }
    }

    /// There is more below, which new text does not scroll to.
    fn is_away(&self) -> bool {
        // As the scrollbar has it: the list knows no end of its own before every row was drawn.
        let above = -self.list.scroll_px_offset_for_scrollbar().y;
        !self.list.is_following_tail() && above + px(1.) < self.list.max_offset_for_scrollbar().y
    }

    /// The conversation, and the way back down from the middle of it.
    fn render_conversation(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.weak_entity();
        let waits = !self.model.state().requests.is_empty();
        let away = self.is_away();
        let margin = self.aside_margin(window);
        div()
            .id("chat-conversation")
            .debug_selector(|| "chat-conversation".into())
            .role(Role::Log)
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(
                list(
                    self.list.clone(),
                    cx.processor(|this, ix, window, cx| this.render_row(ix, window, cx)),
                )
                .size_full(),
            )
            .child(
                canvas(
                    // The list knows where its end is only once it is laid out.
                    move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if this.is_away() != away {
                                cx.notify();
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_0(),
            )
            .vertical_scrollbar(&self.list)
            .when(self.says_restoring && self.is_restoring(), |this| {
                this.child(
                    self.dim_line(cx)
                        .debug_selector(|| "chat-restoring".into())
                        .absolute()
                        .inset_0()
                        .justify_center()
                        .child(spinner(cx.theme().muted_foreground).size_3p5())
                        .child(t!("chat.history.restoring")),
                )
            })
            .when(away, |this| {
                this.child(
                    h_flex()
                        .absolute()
                        .left_0()
                        .right(margin.map_or(px(0.), |margin| margin - px(22.)))
                        .bottom_2()
                        .justify_center()
                        .child(self.render_jump(waits, cx)),
                )
            })
            .into_any_element()
    }

    fn render_jump(&self, waits: bool, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        Button::new("chat-jump")
            .debug_selector(|| "chat-jump".into())
            .small()
            .icon(IconName::ArrowDown)
            .rounded(px(999.))
            .bg(theme.popover)
            .border_1()
            .border_color(if waits { theme.danger } else { theme.border })
            .shadow_sm()
            .map(|this| {
                if waits {
                    this.label(t!("chat.jump.request"))
                } else {
                    this.tooltip(t!("chat.jump.end"))
                        .accessibility_label(t!("chat.jump.end"))
                }
            })
            .on_click(cx.listener(|this, _, _, cx| this.follow(cx)))
            .into_any_element()
    }

    /// Shows a file's change in the Workspace's Diff Pane.
    pub(super) fn show_diff(
        &mut self,
        path: RelativePathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (key, workspace) = (self.key, self.facts.workspace);
        let _ = self.owner.update(cx, |app, cx| {
            app.show_diff_on(key, workspace, path, window, cx)
        });
    }

    /// The Chat has no message and none is on its way.
    pub(super) fn is_empty(&self) -> bool {
        self.sending.is_empty()
            && match self.model.position() {
                // What its Agent said by itself as it started is no conversation yet.
                Some(_) => self.model.state().empty,
                None => !self.facts.started,
            }
    }
}

/// Whether the watch brought the message `id`, into the queue or the conversation.
fn is_shown(model: &ChatModel, id: MessageId) -> bool {
    let queued = &model.queue().messages;
    queued.iter().any(|message| message.id == id)
        || model
            .entries()
            .iter()
            .rev()
            .any(|entry| matches!(&entry.content, EntryContent::User(user) if user.id == Some(id)))
}

/// Tells Condr when the keyboard comes to a Chat and when it leaves.
fn watch_focus(
    handle: &FocusHandle,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> [Subscription; 2] {
    // This view is leased while the callback runs, and Condr looks at every Chat.
    let changed = |this: &mut ChatView, window: &mut Window, cx: &mut Context<ChatView>| {
        let owner = this.owner.clone();
        window.defer(cx, move |window, cx| {
            let _ = owner.update(cx, |app, cx| app.sync_terminal_focus(window, cx));
        });
    };
    [
        cx.on_focus_in(handle, window, changed),
        cx.on_focus_out(handle, window, move |this, _, window, cx| {
            changed(this, window, cx)
        }),
    ]
}

/// The space above a row, in rems: steps stand close, a message starts anew.
fn gap(before: Option<&Row>, row: &Row) -> f32 {
    let step = |row: &Row| matches!(row, Row::Step { .. } | Row::Unknown(_) | Row::Running(_));
    match (before, row) {
        (None, _) => 1.375,
        (Some(before), row) if step(before) && step(row) => 0.375,
        (_, Row::User(_) | Row::Sending(_)) => 1.625,
        // What can be done with the message stands between.
        (Some(Row::User(_)), _) => 0.25,
        _ => 0.875,
    }
}

impl Render for ChatView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "test-support")]
        {
            self.renders += 1;
        }
        self.hold_selection(window, cx);
        self.advance_fold(window, cx);
        self.settle_composer(window, cx);
        self.sync_page_focus(window, cx);
        self.sync_questions(window, cx);
        let body = if let Some(page) = self.render_page(cx) {
            page
        } else if self.is_empty() {
            self.render_empty(window, cx)
        } else {
            v_flex()
                .size_full()
                .child(self.render_conversation(window, cx))
                .child(self.render_foot(window, cx))
                .children(self.render_aside(cx))
                .into_any_element()
        };
        let (view, width) = (cx.weak_entity(), self.width);
        div()
            .debug_selector(|| "chat".into())
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .min_w_0()
            .text_size(rems(0.875))
            .line_height(relative(1.5))
            .child(body)
            .child(
                canvas(
                    move |bounds, _, cx| {
                        if bounds.size.width != width {
                            let _ = view.update(cx, |this, cx| {
                                this.width = bounds.size.width;
                                cx.notify();
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
    }
}
