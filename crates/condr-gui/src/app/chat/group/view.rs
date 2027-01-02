//! One group chat as its Pane shows it (ADR 0120): what its watch brought, and how this
//! Client looks at it, as a Chat's view does for a Chat. The Chats it needs beside its own
//! entries, the Member's that is open and those that wait for the person, are views of their
//! own, which Condr keeps and hands over.

use super::super::completion::Person;
use super::super::composer::{Composer, Composes as _, DefaultSend};
use super::super::host::Host;
use super::super::images::ChatImages;
use super::super::rows::difference;
use super::super::scroll;
use super::super::texts::{Places, Texts};
use super::super::view::{COLUMN, ChatView, watch_focus};
use super::device::target;
use super::foot::Asked;
use crate::app::pane_drop::drop_target;
use crate::app::settings::{FontSetting, Fonts};
use crate::app::{Condr, ConnectionKey};
use condr_client::chat::Received;
use condr_client::group::MEMBER_LINK;
use condr_client::group::{Goes, GroupModel};
use condr_core::chat::{EntryId, MessageId, MessagePart};
use condr_core::group::{GroupMemberState, GroupReply, GroupUpdate};
use condr_core::protocol::{
    Failure, GroupMessageRef, GroupPage, GroupPageRequest, GroupRequest, GroupSend,
};
use condr_core::{AgentState, PaneId, WorkspaceId};
use gpui_kit::component::input::Escape;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// From this width the Members have a column beside the conversation. At the default text
/// size, as larger text needs more.
const WIDE: Pixels = px(720.);
/// Below this width there is less at the sides.
const NARROW: Pixels = px(460.);

/// What the view knows of the Session and its Device, as a Chat's view does.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct GroupFacts {
    pub(super) workspace: WorkspaceId,
    pub(super) root: PathBuf,
    /// The Leader's, for what a Member says of files.
    pub(super) places: Places,
    pub(super) connected: bool,
    pub(super) fonts: Fonts,
    pub(super) default_send: DefaultSend,
    /// Focus Chat gives it the keyboard.
    pub(super) led_to: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Row {
    Earlier,
    Entry(u64),
    Sending(MessageId),
    /// A Member at work on what the person said, where its answer will stand.
    Awaited(PaneId),
    /// The others at work.
    Others,
}

/// A message on its way.
pub(super) struct Sending {
    pub(super) id: MessageId,
    pub(super) parts: Vec<MessagePart>,
    pub(super) reply: Option<GroupReply>,
    /// Everyone it goes to is at work, so it will wait rather than stand in the conversation.
    pub(super) queued: bool,
    /// The Server has it; the watch shows it next.
    answered: bool,
}

pub(in crate::app) struct GroupView {
    pub(super) owner: WeakEntity<Condr>,
    pub(super) key: ConnectionKey,
    pub(super) pane: PaneId,
    pub(super) facts: GroupFacts,
    pub(super) model: GroupModel,
    pub(super) texts: Texts,
    images: ChatImages,
    pub(super) rows: Vec<Row>,
    pub(super) list: ListState,
    held: bool,
    /// An earlier page is on its way.
    loading: bool,
    earlier_failed: Option<SharedString>,
    pub(super) sending: Vec<Sending>,
    /// What the messages asked for back replied to, and whom they went to.
    taking_back: HashMap<MessageId, (Option<GroupReply>, Vec<String>)>,
    /// What the message being written replies to.
    pub(super) reply: Option<GroupReply>,
    pub(super) watch_failed: Option<SharedString>,
    pub(super) composer: Composer,
    /// The Member whose Chat is open.
    pub(super) open: Option<PaneId>,
    /// Each of the others at work has its line.
    pub(super) others_open: bool,
    /// The Chats it needs, as Condr has them.
    pub(super) chats: HashMap<PaneId, (Entity<ChatView>, Subscription)>,
    /// What is on show of all that the Members ask.
    pub(super) asked: Option<Asked>,
    /// The form drawn last, whose keyboard goes back to the composer with it.
    pub(super) form: Option<FocusHandle>,
    width: Pixels,
    window: AnyWindowHandle,
    _focus: [Subscription; 2],
    focus_handle: FocusHandle,
    /// Draws how long each Member has worked each second.
    clock: Option<Task<()>>,
    /// The rows built since the last look, for the tests that count them.
    #[cfg(feature = "test-support")]
    pub(in crate::app) rows_built: Vec<usize>,
}

impl Focusable for GroupView {
    /// The open Member's Chat where it covers the group, else the composer.
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.open_chat().filter(|_| !self.is_wide()) {
            Some(chat) => chat.focus_handle(cx),
            None => self.composer.input.focus_handle(cx),
        }
    }
}

impl Host for GroupView {
    fn led_to(&self) -> bool {
        self.facts.led_to
    }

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

    fn people(&self, query: &str) -> Vec<Person> {
        self.people_named(query)
    }

    fn follow_link(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(name) = url.strip_prefix(MEMBER_LINK) else {
            return false;
        };
        if let Some(member) = self.model.member(name).map(|member| member.pane) {
            self.open_member(Some(member), window, cx);
        }
        true
    }
}

impl GroupView {
    pub(super) fn new(
        owner: WeakEntity<Condr>,
        key: ConnectionKey,
        pane: PaneId,
        facts: GroupFacts,
        draft: Vec<MessagePart>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = scroll::conversation();
        let view = cx.weak_entity();
        // As in a Chat, a row's height counts once its text is read.
        list.set_item_measurement_readiness(move |ix, cx| {
            view.upgrade().is_none_or(|view| {
                let view = view.read(cx);
                view.rows.get(ix).is_none_or(|row| match row {
                    Row::Entry(id) => !view.texts.is_parsing(&text_key(*id), cx),
                    _ => true,
                })
            })
        });
        cx.on_release(|this, cx| this.images.release(cx)).detach();
        if let Some(owner) = owner.upgrade() {
            cx.observe(&owner, |this, owner, cx| {
                let facts = owner.read(cx).group_facts(this.key, this.pane);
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
            model: GroupModel::default(),
            texts: Texts::default(),
            images: ChatImages::default(),
            rows: Vec::new(),
            list,
            held: false,
            loading: false,
            earlier_failed: None,
            sending: Vec::new(),
            taking_back: HashMap::new(),
            reply: None,
            watch_failed: None,
            open: None,
            others_open: false,
            chats: HashMap::new(),
            asked: None,
            form: None,
            width: px(0.),
            window: window.window_handle(),
            _focus: watch_focus(&focus_handle, window, cx),
            focus_handle,
            clock: None,
            #[cfg(feature = "test-support")]
            rows_built: Vec::new(),
        }
    }

    /// The Pane is on screen in `window`.
    pub(super) fn present(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.window != window.window_handle() {
            self.window = window.window_handle();
            self.composer.move_to(window, cx);
            self.form = None;
            self._focus = watch_focus(&self.focus_handle, window, cx);
            cx.notify();
        }
    }

    /// The keyboard is somewhere in this group chat, a Member's Chat in it included.
    pub(in crate::app) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.window == window.window_handle() && self.focus_handle.contains_focused(window, cx)
    }

    /// The keyboard is where the person writes to the group, or answers a Member in it.
    fn writes(&self, window: &Window, cx: &App) -> bool {
        let form = self.form.as_ref();
        self.composer.input.focus_handle(cx).is_focused(window)
            || form.is_some_and(|form| form.contains_focused(window, cx))
    }

    // The Members' Chats.

    /// The Members whose Chats it needs.
    pub(super) fn wanted(&self) -> HashSet<PaneId> {
        let waits = |member: &&GroupMemberState| member.state == AgentState::Blocked;
        let members = self.model.members().iter();
        members
            .filter(waits)
            .map(|member| member.pane)
            .chain(self.open)
            .collect()
    }

    /// Condr has the Chats it needs, in `chats`.
    pub(super) fn has_chats(
        &mut self,
        chats: Vec<(PaneId, Entity<ChatView>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let gone = self
            .chats
            .extract_if(|pane, _| chats.iter().all(|(wanted, _)| wanted != pane));
        let gone: Vec<_> = gone.collect();
        let mut changed = !gone.is_empty();
        let mut chats_gone = gone.iter().map(|(_, (chat, _))| chat.read(cx));
        if chats_gone.any(|chat| chat.has_focus(window, cx)) {
            let focus = self.focus_handle(cx);
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        for (pane, chat) in chats {
            if self.chats.contains_key(&pane) {
                continue;
            }
            changed = true;
            // It covers the composer, and is what is written in now.
            if self.open == Some(pane) && !self.is_wide() && self.has_focus(window, cx) {
                let focus = chat.focus_handle(cx);
                window.defer(cx, move |window, cx| focus.focus(window, cx));
            }
            let observed = cx.observe(&chat, |_, _, cx| cx.notify());
            self.chats.insert(pane, (chat, observed));
        }
        if changed {
            cx.notify();
        }
    }

    /// Has Condr look again at which Chats are needed; it may be what updates this view.
    fn ask_for_chats(&self, cx: &mut Context<Self>) {
        let (owner, window) = (self.owner.clone(), self.window);
        cx.defer(move |cx| {
            let _ = owner.update(cx, |app, cx| {
                app.in_window(window, cx, |app, window, cx| app.sync_chats(window, cx));
            });
        });
    }

    /// The Chat of the open Member, once it is here.
    pub(super) fn open_chat(&self) -> Option<&Entity<ChatView>> {
        Some(&self.chats.get(&self.open?)?.0)
    }

    /// Opens a Member's Chat beside the group, or over it where there is no room for both;
    /// `None` closes it.
    pub(in crate::app) fn open_member(
        &mut self,
        member: Option<PaneId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.open == member {
            return;
        }
        self.open = member;
        self.ask_for_chats(cx);
        // A click took the keyboard from where it was, and what had it may be gone.
        if member.is_none() || self.has_focus(window, cx) {
            let focus = self.focus_handle(cx);
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        cx.notify();
    }

    // What the Server says.

    pub(in crate::app) fn received(
        &mut self,
        outcome: Result<GroupUpdate, Failure>,
        cx: &mut Context<Self>,
    ) -> Received<()> {
        let wanted = self.wanted();
        let changes = match self.model.receive(outcome) {
            Received::Applied(changes) => changes,
            Received::Reopen => return Received::Reopen,
            Received::Ended(reason) => {
                self.watch_failed = Some(reason.clone().into());
                cx.notify();
                return Received::Ended(reason);
            }
        };
        self.watch_failed = None;
        if changes.replaced {
            self.loading = false;
            self.earlier_failed = None;
            let here: HashSet<EntryId> = self
                .model
                .entries()
                .iter()
                .map(|entry| text_key(entry.id))
                .collect();
            self.texts.retain(|key| here.contains(key));
        }
        let model = &self.model;
        self.sending
            .retain(|sending| !sending.answered && !is_shown(model, sending.id));
        let gone = |pane: &PaneId| !self.model.members().iter().any(|m| m.pane == *pane);
        if changes.state && self.open.as_ref().is_some_and(gone) {
            self.open = None;
        }
        self.sync_rows();
        if changes.replaced || changes.state {
            // Whether a failure can be tried again goes by the state.
            self.list.remeasure_items(0..self.rows.len());
        } else {
            for id in &changes.entries {
                if let Some(ix) = self.rows.iter().rposition(|row| *row == Row::Entry(*id)) {
                    self.list.remeasure_items(ix..ix + 1);
                }
            }
        }
        self.sync_clock(cx);
        if self.wanted() != wanted {
            self.ask_for_chats(cx);
        }
        cx.notify();
        Received::Applied(())
    }

    /// The connection is gone; what is here stays.
    fn disconnected(&mut self) {
        self.model.disconnected();
        self.images.disconnected();
        self.loading = false;
        self.earlier_failed = None;
    }

    fn sync_rows(&mut self) {
        let earlier = self.model.has_earlier().then_some(Row::Earlier);
        let entries = self
            .model
            .entries()
            .iter()
            .map(|entry| Row::Entry(entry.id));
        let sending = self.sending.iter().filter(|sending| !sending.queued);
        let mut new: Vec<Row> = earlier
            .into_iter()
            .chain(entries)
            .chain(sending.map(|sending| Row::Sending(sending.id)))
            .collect();
        // Work in a Member's own Chat leaves a group nobody wrote in as it is.
        if !new.is_empty() {
            new.extend(self.rows_at_work());
        }
        if let Some((range, count)) = difference(&self.rows, &new) {
            self.list.splice(range, count);
        }
        self.rows = new;
    }

    /// The last row's height is another.
    pub(super) fn remeasure_last(&self) {
        let rows = self.rows.len();
        self.list.remeasure_items(rows.saturating_sub(1)..rows);
    }

    /// Somebody is at work, or asks.
    pub(in crate::app) fn is_busy(&self) -> bool {
        self.model.members().iter().any(super::members::is_busy)
    }

    /// Nothing was said in it yet.
    pub(in crate::app) fn is_unused(&self) -> bool {
        let state = self.model.state();
        let waits = state.is_none_or(|state| !state.queue.is_empty());
        !waits && self.model.entries().is_empty() && self.sending.is_empty()
    }

    fn sync_clock(&mut self, cx: &mut Context<Self>) {
        if !self.is_busy() {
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

    // What the person writes.

    /// Whether what is written can go now.
    pub(super) fn can_send(&self, cx: &App) -> bool {
        self.model.state().is_some() && self.composer.is_ready() && !self.composer.is_empty(cx)
    }

    /// Whom a message goes to.
    pub(super) fn goes(&self, parts: &[MessagePart]) -> Goes {
        self.model.goes(parts, self.reply.as_ref())
    }

    /// Sends what is written: into the Turns of those at work or for after them, as Settings
    /// has it, or with `other` the other way.
    fn send_written(&mut self, other: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_send(cx) {
            return;
        }
        let parts = self.composer.draft(cx);
        let steer = (self.facts.default_send == DefaultSend::Steer) != other;
        let to = self.goes(&parts);
        let works = |member: &GroupMemberState| {
            let named = match &to {
                Goes::Everyone => true,
                Goes::To(names) => names.contains(&member.name),
            };
            !named || super::members::is_busy(member)
        };
        let queued = !steer && self.model.members().iter().all(works);
        self.composer.clear(window, cx);
        self.draft_changed(cx);
        let id = MessageId::from_uuid(uuid::Uuid::now_v7());
        let reply = self.reply.take();
        self.sending.push(Sending {
            id,
            parts: parts.clone(),
            reply: reply.clone(),
            queued,
            answered: false,
        });
        let message = GroupSend {
            target: target(self.pane),
            id,
            parts,
            to: Vec::new(),
            reply_to: reply.map(|reply| reply.entry),
            steer,
        };
        let key = self.key;
        let _ = self
            .owner
            .update(cx, |app, _| app.send_group_message(key, message));
        self.sync_rows();
        self.follow(cx);
    }

    /// The Server took the message `id`.
    pub(super) fn sent(&mut self, id: MessageId, cx: &mut Context<Self>) {
        for sending in &mut self.sending {
            sending.answered |= sending.id == id;
        }
        // Kept until the watch has moved on, unless it already shows it.
        if is_shown(&self.model, id) {
            self.sending.retain(|sending| sending.id != id);
            self.sync_rows();
        }
        cx.notify();
    }

    /// The Server refused the message `id`, which goes back to the composer.
    pub(super) fn unsent(&mut self, id: MessageId, cx: &mut Context<Self>) {
        let Some(ix) = self.sending.iter().position(|sending| sending.id == id) else {
            return;
        };
        let sending = self.sending.remove(ix);
        self.back_to_composer(sending.parts, sending.reply, cx);
        self.sync_rows();
    }

    /// Asks for a message back that waits.
    pub(super) fn take_back(&mut self, id: MessageId, cx: &mut Context<Self>) {
        let queue = self.model.state().map_or(&[][..], |state| &state.queue);
        if let Some(queued) = queue.iter().find(|queued| queued.message.id == id) {
            let message = &queued.message;
            let taken = (message.reply.clone(), message.to.clone());
            self.taking_back.insert(id, taken);
        }
        let target = target(self.pane);
        self.ask_group(
            GroupRequest::TakeBackGroupMessage(GroupMessageRef { target, id }),
            cx,
        );
    }

    pub(super) fn taken_back(
        &mut self,
        id: MessageId,
        parts: Vec<MessagePart>,
        cx: &mut Context<Self>,
    ) {
        let (reply, to) = self.taking_back.remove(&id).unwrap_or_default();
        let parts = self.model.named_again(parts, reply.as_ref(), to);
        self.back_to_composer(parts, reply, cx);
    }

    fn back_to_composer(
        &mut self,
        parts: Vec<MessagePart>,
        reply: Option<GroupReply>,
        cx: &mut Context<Self>,
    ) {
        self.composer.give_back(parts);
        self.reply = reply.or(self.reply.take());
        self.draft_changed(cx);
        cx.notify();
    }

    /// The next message replies to `entry`.
    pub(in crate::app) fn reply_to(
        &mut self,
        entry: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reply = self.model.reply(entry);
        self.composer.input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Sends a request about the group that a click asked for.
    pub(super) fn ask_group(&self, request: GroupRequest, cx: &mut App) -> bool {
        let key = self.key;
        self.owner
            .update(cx, |app, _| app.ask_group(key, request))
            .unwrap_or(false)
    }

    // The conversation.

    /// Asks for the page before the first entry here, once.
    fn load_earlier(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.model.earlier_page(target(self.pane)) else {
            return;
        };
        if !self.loading && self.earlier_failed.is_none() {
            self.loading = self.ask_group(GroupRequest::GetGroupEntries(page), cx);
        }
    }

    /// An earlier page, put before what is here without moving it.
    pub(super) fn earlier_page(
        &mut self,
        request: GroupPageRequest,
        page: Result<GroupPage, String>,
        cx: &mut Context<Self>,
    ) {
        if !std::mem::take(&mut self.loading) {
            return;
        }
        match page {
            Ok(page) => {
                let top = self.list.logical_scroll_top();
                let before = self.rows.len();
                if !self.model.take_page(&request, page) {
                    return;
                }
                self.sync_rows();
                // What stood below the row that asked for it is what the person was reading.
                if top.item_ix == 0 && !self.list.is_following_tail() {
                    self.list.scroll_to(ListOffset {
                        item_ix: (self.rows.len() + 1).saturating_sub(before),
                        offset_in_item: px(0.),
                    });
                }
            }
            Err(reason) => {
                self.earlier_failed = Some(reason.into());
                self.list.remeasure_items(0..1);
            }
        }
        cx.notify();
    }

    fn retry_earlier(&mut self, cx: &mut Context<Self>) {
        self.earlier_failed = None;
        self.list.remeasure_items(0..1);
        cx.notify();
    }

    /// Goes to the end and stays there as it grows.
    pub(super) fn follow(&mut self, cx: &mut Context<Self>) {
        self.held = false;
        self.list.set_follow_mode(FollowMode::Tail);
        cx.notify();
    }

    /// How much larger the text is than by default.
    fn scale(&self) -> f32 {
        self.facts.fonts.interface.size / FontSetting::DEFAULT_SIZE
    }

    /// There is room for the Members, or one's Chat, beside the conversation.
    pub(super) fn is_wide(&self) -> bool {
        self.width >= WIDE * self.scale()
    }

    fn gutter(&self) -> Pixels {
        if self.width < NARROW * self.scale() {
            px(12.)
        } else {
            px(22.)
        }
    }

    /// `child` in the conversation's column.
    pub(super) fn column(&self, child: impl IntoElement) -> Div {
        h_flex()
            .w_full()
            .items_start()
            .justify_center()
            .px(self.gutter())
            .child(div().w_full().min_w_0().max_w(rems(COLUMN)).child(child))
    }

    fn render_row(&mut self, ix: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(ix).cloned() else {
            return div().into_any_element();
        };
        #[cfg(feature = "test-support")]
        self.rows_built.push(ix);
        let before = ix.checked_sub(1).and_then(|ix| self.rows.get(ix));
        let gap = match (before, &row) {
            (None, _) => 1.375,
            // What can be done with the message stands between.
            (Some(Row::Entry(id)), _) if self.is_mine(*id) => 0.25,
            (Some(Row::Awaited(_)), Row::Awaited(_) | Row::Others) => 0.625,
            _ => 1.125,
        };
        let last = ix + 1 == self.rows.len();
        let row = match row {
            Row::Earlier => {
                self.load_earlier(cx);
                let failed = self.earlier_failed.as_ref();
                super::super::entries::earlier(failed, Self::retry_earlier, cx)
            }
            Row::Entry(id) => self.render_entry(id, cx),
            Row::Sending(id) => self.render_sending(id, cx),
            Row::Awaited(member) => self.render_awaited(member, cx),
            Row::Others => self.render_others(cx),
        };
        self.column(row)
            .pt(rems(gap))
            .when(last, |this| this.pb(rems(1.5)))
            .into_any_element()
    }

    fn render_conversation(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let away = scroll::is_away(&self.list);
        div()
            .id("group-conversation")
            .debug_selector(|| "group-conversation".into())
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
            .child(scroll::watch_away(
                away,
                |this: &Self| scroll::is_away(&this.list),
                cx,
            ))
            .vertical_scrollbar(&self.list)
            .when(away, |this| {
                this.child(
                    h_flex()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_2()
                        .justify_center()
                        .child(scroll::jump_button(None, Self::follow, cx)),
                )
            })
            .into_any_element()
    }

    /// Files dropped here go to what is written in `pane`.
    pub(super) fn takes_files(&self, pane: PaneId, focus: FocusHandle) -> Option<Stateful<Div>> {
        let connected = self.facts.connected;
        connected.then(|| drop_target(self.owner.clone(), self.key, pane, focus))
    }

    /// Nothing was said and nothing is on its way.
    fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.sending.is_empty()
    }

    /// A group nobody has written in yet.
    fn render_empty(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let foot = self.render_foot(window, cx);
        let crew = self.render_crew(cx);
        let team = self.model.state().map(|state| state.team.clone());
        v_flex()
            .debug_selector(|| "group-empty".into())
            .flex_1()
            .min_h_0()
            .w_full()
            .justify_center()
            .gap(rems(1.125))
            .child(
                div()
                    .text_size(rems(1.125))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_center()
                    .children(team),
            )
            .child(crew)
            .child(self.column(foot))
            .into_any_element()
    }
}

/// Whether the watch brought the message `id`, among those that wait or what was said.
fn is_shown(model: &GroupModel, id: MessageId) -> bool {
    use condr_core::group::GroupEntryContent::Message;
    let queue = model.state().map_or(&[][..], |state| &state.queue);
    queue.iter().any(|queued| queued.message.id == id)
        || (model.entries().iter().rev())
            .any(|entry| matches!(&entry.content, Message(message) if message.id == id))
}

/// An entry's text by the entry.
pub(super) fn text_key(entry: u64) -> EntryId {
    EntryId::new(entry.to_string())
}

impl Render for GroupView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        scroll::hold_selection(&self.list, &mut self.held, window, cx);
        self.settle_written(window, cx);
        self.show_hint(t!("group.composer.hint").into(), window, cx);
        let wide = self.is_wide();
        let panel = self.render_panel(window, cx);
        let covered = panel.is_some() && !wide;
        if covered && self.writes(window, cx) {
            let focus = self.focus_handle(cx);
            window.defer(cx, move |window, cx| focus.focus(window, cx));
        }
        let main = (!covered).then(|| {
            let strip = (!wide && self.model.state().is_some()).then(|| self.render_strip(cx));
            let body = if self.model.state().is_none() && self.watch_failed.is_none() {
                div().flex_1().into_any_element()
            } else if self.is_empty() && self.model.state().is_some() {
                self.render_empty(window, cx)
            } else {
                let conversation = self.render_conversation(cx);
                let foot = self.render_foot(window, cx);
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(conversation)
                    .child(self.column(foot).flex_none().pt_1p5().pb_2())
                    .into_any_element()
            };
            let focus = self.composer.input.focus_handle(cx);
            v_flex()
                .relative()
                .flex_1()
                .h_full()
                .min_w_0()
                .children(strip)
                .child(body)
                .children(self.takes_files(self.pane, focus))
        });
        let members = (wide && panel.is_none()).then(|| self.render_members(cx));
        h_flex()
            .debug_selector(|| "group".into())
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .min_w_0()
            .items_stretch()
            .text_size(rems(0.875))
            .line_height(relative(1.5))
            .bg(cx.theme().background)
            // From the open Member's Chat, where nothing else had use for it.
            .on_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.open.is_some() {
                    this.open_member(None, window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .children(main)
            .children(members)
            .children(panel)
            .child(scroll::watch_width(
                self.width,
                |this, width| this.width = width,
                cx,
            ))
    }
}
