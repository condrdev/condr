//! Going back in a conversation (ADR 0115): a message written anew in its own place, with
//! what came after it dimmed until it is sent, and another Chat that begins with an answer.
//! The Server lets go of nothing before the Agent is there, so until then all of it is here.

use super::composer::Written;
use super::device::BY;
use super::entries::dimmed;
use super::host::Host as _;
use super::rows::Row;
use super::view::ChatView;
use crate::widgets::dialogs::{DangerConfirm, confirm_danger};
use crate::widgets::format::message_time;
use condr_core::chat::{
    Editing, EntryContent, EntryId, MessageId, MessagePart, TurnId, plain_text,
};
use condr_core::protocol::{ChatFork, ChatMessageRef, ChatRequest, ChatSend};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::time::{Duration, Instant};

/// How soon the second `Esc` follows the first.
const TWICE: Duration = Duration::from_secs(1);

/// A message being written anew.
pub(super) struct Edit {
    pub(super) message: EntryId,
    /// What was being written before, which comes back.
    pub(super) aside: Written,
    /// The Agent changed files after the message, and those stay as they are.
    files_stay: bool,
}

impl ChatView {
    /// Has the message written anew, from `parts`; the composer takes them with the window.
    pub(super) fn edit(
        &mut self,
        message: EntryId,
        parts: Vec<MessagePart>,
        cx: &mut Context<Self>,
    ) {
        self.composer.to_edit = Some((message, parts));
        cx.notify();
    }

    pub(super) fn settle_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((message, parts)) = self.composer.to_edit.take() else {
            return;
        };
        let written = self.composer.take(window, cx);
        let before = self.composer.edit.take();
        self.composer.edit = Some(Edit {
            files_stay: self.model.changed_files_since(&message),
            message,
            aside: before.map_or(written, |before| before.aside),
        });
        self.composer.put(parts, window, cx);
        self.composer.input.focus_handle(cx).focus(window, cx);
    }

    /// Looks again at what came after the message.
    pub(super) fn sync_edit(&mut self) {
        if let Some(edit) = &mut self.composer.edit {
            edit.files_stay = self.model.changed_files_since(&edit.message);
        }
    }

    /// Goes on with what was being written before, as if nothing had been edited.
    pub(super) fn leave_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(edit) = self.composer.edit.take() else {
            return false;
        };
        self.composer.restore(edit.aside, window, cx);
        cx.notify();
        true
    }

    /// `Esc` in an empty composer, the second time in a row: edits the last message.
    pub(super) fn edit_last(&mut self, cx: &mut Context<Self>) -> bool {
        let before = self.composer.escaped.replace(Instant::now());
        if before.is_none_or(|before| before.elapsed() > TWICE) || !self.composer.is_empty(cx) {
            return false;
        }
        let last = self.model.last_editable().map(|entry| entry.id.clone());
        let sent = self.sending.is_empty();
        let Some(last) = last.filter(|_| sent && self.model.can_write()) else {
            return false;
        };
        self.composer.escaped = None;
        if let Some(ix) = self.rows.iter().position(|row| is_message(row, &last)) {
            self.list.scroll_to_reveal_item(ix);
        }
        self.edit_entry(&last, cx);
        true
    }

    fn edit_entry(&mut self, id: &EntryId, cx: &mut Context<Self>) {
        let entry = self.model.entry(id).map(|entry| &entry.content);
        if let Some(EntryContent::User(user)) = entry {
            let parts = user.parts.clone();
            self.edit(id.clone(), parts, cx);
        }
    }

    /// Sends what is written in the place of the message.
    pub(super) fn send_edited(
        &mut self,
        end_others: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parts = self.composer.draft(cx);
        let Some(edit) = self.composer.edit.take() else {
            return;
        };
        self.composer.restore(edit.aside, window, cx);
        let id = MessageId::from_uuid(uuid::Uuid::now_v7());
        let message = ChatSend {
            replaces: Some(edit.message),
            end_others,
            ..ChatSend::new(self.pane, id, parts, BY)
        };
        self.send_message(message, cx);
    }

    /// The Agent left `processes` running, which end with the edit.
    pub(super) fn confirm_edit(&self, processes: String, cx: &mut Context<Self>) {
        let (view, handle) = (cx.weak_entity(), self.window);
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                // The composer has the message before the question takes the keyboard.
                let _ = view.update(cx, |view, cx| view.settle_edit(window, cx));
                let confirm = DangerConfirm::new(
                    t!("chat.edit.confirm"),
                    t!("handover.confirm.chat_ends", processes = processes),
                    t!("chat.composer.send"),
                );
                let send = |view: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    view.send_edited(true, window, cx);
                };
                confirm_danger(view, confirm, send, window, cx);
            });
        });
    }

    /// Asks for a queued message back; one that was to take another's place is edited again.
    pub(super) fn take_back(&mut self, id: MessageId, cx: &mut Context<Self>) -> bool {
        let pane = self.pane;
        let mut queued = self.model.queue().messages.iter();
        let message = queued.find(|message| message.id == id);
        if let Some(of) = message.and_then(|message| message.replaces.clone()) {
            self.taking_back.insert(id, of);
        }
        let request = ChatRequest::TakeBackChatMessage(ChatMessageRef { pane, id });
        self.ask(request, cx)
    }

    /// The row stands after the message that is edited, or is that one.
    pub(super) fn is_left_behind(&self, ix: usize) -> bool {
        self.composer.edit.as_ref().is_some_and(|edit| {
            let mut rows = self.rows[..=ix].iter();
            rows.any(|row| is_message(row, &edit.message))
        })
    }

    /// The message whose place another is about to take, which is shown there already.
    pub(super) fn replaced(&self) -> Option<&EntryId> {
        let sending = self.sending.iter().find_map(|it| it.replaces.as_ref());
        sending.or_else(|| self.model.replacing()?.replaces.as_ref())
    }

    /// When a message was sent and what can be done with it, under it while the pointer is
    /// on it.
    pub(super) fn render_message_actions(
        &self,
        id: &EntryId,
        group: SharedString,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let entry = self.model.entry(id)?;
        let EntryContent::User(user) = &entry.content else {
            return None;
        };
        let text = plain_text(&user.parts);
        let now = jiff::ZonedDateTime::now();
        let time = entry.at.and_then(|at| message_time(at, &now));
        let editing = self.model.editing(entry);
        let edit = (editing != Editing::No && self.model.can_write()).then(|| {
            let id = id.clone();
            let compacted = editing == Editing::Compacted;
            Button::new(SharedString::from(format!("chat-edit-{id}")))
                .debug_selector(|| "chat-edit".into())
                .ghost()
                .xsmall()
                .icon(Glyph::Pencil)
                // Disabled it has a dimmer color of its own.
                .when(!compacted, |it| it.text_color(cx.theme().muted_foreground))
                .disabled(compacted)
                .tooltip(if compacted {
                    t!("chat.edit.compacted")
                } else {
                    t!("chat.edit.action")
                })
                .accessibility_label(t!("chat.edit.action"))
                .on_click(cx.listener(move |this, _, _, cx| this.edit_entry(&id, cx)))
        });
        Some(
            h_flex()
                .h(rems(1.25))
                .gap_0p5()
                .invisible()
                .group_hover(group, |style| style.visible())
                .children(time.map(|time| {
                    div()
                        .debug_selector(|| "chat-message-time".into())
                        .pr_1()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(time)
                }))
                .children(edit)
                .when(!text.trim().is_empty(), |this| {
                    let copy = Clipboard::new(SharedString::from(format!("chat-copy-{id}")))
                        .xsmall()
                        .tooltip(t!("chat.copy"))
                        .accessibility_label(t!("chat.copy"))
                        .value(text);
                    this.child(dimmed(copy).debug_selector(|| "chat-copy-message".into()))
                }),
        )
    }

    /// Opens another Chat that begins as this one, up to the Turn's answer.
    pub(super) fn render_fork(&self, turn: &TurnId, cx: &mut Context<Self>) -> Option<Button> {
        self.model.turn(turn).filter(|it| self.model.forks(it))?;
        let (pane, turn) = (self.pane, turn.clone());
        Some(
            Button::new(SharedString::from(format!("chat-fork-{turn}")))
                .debug_selector(|| "chat-fork".into())
                .ghost()
                .xsmall()
                .text_color(cx.theme().muted_foreground)
                .icon(Glyph::Split)
                .tooltip(t!("chat.fork"))
                .accessibility_label(t!("chat.fork"))
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    if event.click_count() == 1 {
                        let turn = Some(turn.clone());
                        let fork = ChatFork { pane, turn, by: BY };
                        this.ask(ChatRequest::ForkChat(fork), cx);
                    }
                })),
        )
    }

    /// Says in the composer that a message is being edited, and the way out.
    pub(super) fn render_edit(&self, cx: &mut Context<Self>) -> Option<Div> {
        let edit = self.composer.edit.as_ref()?;
        let theme = cx.theme();
        let title = t!("chat.edit.title");
        let line = if edit.files_stay {
            format!("{title} · {}", t!("chat.edit.files_stay"))
        } else {
            title.into_owned()
        };
        Some(
            h_flex()
                .debug_selector(|| "chat-editing".into())
                .w_full()
                .min_w_0()
                .pl_3p5()
                .pr_2()
                .pt_1p5()
                .gap_1p5()
                .text_size(rems(0.8125))
                .text_color(theme.muted_foreground)
                .child(Icon::new(Glyph::Pencil).size_3p5().flex_none())
                .child(div().flex_1().min_w_0().truncate().child(line))
                .child(
                    Button::new("chat-edit-cancel")
                        .debug_selector(|| "chat-edit-cancel".into())
                        .flex_none()
                        .ghost()
                        .xsmall()
                        .icon(Glyph::X)
                        .tooltip(t!("dialogs.cancel"))
                        .accessibility_label(t!("dialogs.cancel"))
                        .on_click(
                            cx.listener(|this, _, window, cx| _ = this.leave_edit(window, cx)),
                        ),
                ),
        )
    }
}

fn is_message(row: &Row, id: &EntryId) -> bool {
    matches!(row, Row::User(message) if message == id)
}
