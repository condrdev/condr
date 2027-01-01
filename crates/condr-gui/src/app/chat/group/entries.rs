//! What was said in a group chat and what happened in it (ADR 0120): the person's messages at
//! the right as in a Chat, each Member's under its Agent's mark and its name, and quiet lines
//! between.

use super::super::device::actor;
use super::super::entries::{dim_line, dimmed, message_text, sender_line, sender_name, tinted};
use super::super::host::Host as _;
use super::super::image_strip::DrawsImages as _;
use super::super::texts::{TextKey, markdown_view};
use super::view::{GroupView, text_key};
use crate::widgets::format::message_time;
use crate::widgets::git_marks::diff_stat;
use crate::widgets::icons::agent_mark;
use crate::widgets::problem_box::{Tone, problem_box};
use condr_core::PaneId;
use condr_core::chat::{
    ChatImage, MessageId, MessagePart, RequestOutcome, Sender, SenderKind, plain_text,
};
use condr_core::group::{GroupEntry, GroupEntryContent, GroupMessage, mentions};
use condr_core::protocol::ChatRequest;
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::ops::Range;
use std::rc::Rc;

/// The most of the column one of the person's messages takes.
const MOST: f32 = 0.82;

/// Who someone is to the person: a Member or an outside Agent by its name.
pub(super) fn author(sender: &Sender) -> SharedString {
    if sender.is_user_in_app() {
        t!("group.you").into()
    } else {
        sender_name(sender).1
    }
}

impl GroupView {
    /// The person wrote the entry.
    pub(super) fn is_mine(&self, entry: u64) -> bool {
        let message = self.model.message(entry);
        message.is_some_and(|message| message.from.kind == SenderKind::User)
    }

    pub(super) fn names(&self) -> Vec<&str> {
        let members = self.model.members().iter();
        members.map(|member| member.name.as_str()).collect()
    }

    pub(super) fn render_entry(&mut self, id: u64, cx: &mut Context<Self>) -> AnyElement {
        let Some(GroupEntry { at, content, .. }) = self.model.entry(id).cloned() else {
            return div().into_any_element();
        };
        let line = match content {
            GroupEntryContent::Message(message) if message.from.kind == SenderKind::User => {
                return self.render_mine(id, at, &message, cx);
            }
            GroupEntryContent::Message(message) => {
                return self.render_said(id, at, &message, cx);
            }
            GroupEntryContent::Failed { member, detail } => {
                return self.render_failed(id, at, &member, detail, cx);
            }
            GroupEntryContent::Unknown => {
                return dim_line(cx)
                    .debug_selector(|| "group-unknown".into())
                    .child(Icon::new(Glyph::Puzzle).size_3p5().flex_none())
                    .child(t!("chat.unknown"))
                    .into_any_element();
            }
            GroupEntryContent::Joined { member, .. } => t!("group.line.joined", name = member),
            GroupEntryContent::Left { member } => t!("group.line.left", name = member),
            GroupEntryContent::Silent { member } => t!("group.line.silent", name = member),
            GroupEntryContent::Answered {
                member,
                request,
                outcome,
                by,
            } => {
                let (by, name) = (author(&by), member);
                match outcome {
                    RequestOutcome::Allowed => {
                        t!(
                            "group.line.allowed",
                            by = by,
                            name = name,
                            request = request
                        )
                    }
                    RequestOutcome::AlwaysAllowed => {
                        t!("group.line.always", by = by, name = name, request = request)
                    }
                    RequestOutcome::Denied => {
                        t!("group.line.denied", by = by, name = name, request = request)
                    }
                    RequestOutcome::Answered => {
                        t!(
                            "group.line.answered",
                            by = by,
                            name = name,
                            request = request
                        )
                    }
                }
            }
            GroupEntryContent::Stopped { member, by } => match (member, by.as_ref().map(author)) {
                (None, Some(by)) => t!("group.line.stopped_all_by", by = by),
                (None, None) => t!("group.line.stopped_all"),
                (Some(name), Some(by)) => t!("group.line.stopped_by", by = by, name = name),
                (Some(name), None) => t!("group.line.stopped", name = name),
            },
        };
        h_flex()
            .debug_selector(|| "group-line".into())
            .w_full()
            .justify_center()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(div().min_w_0().truncate().child(line.into_owned()))
            .into_any_element()
    }

    /// A message on its way.
    pub(super) fn render_sending(&mut self, id: MessageId, cx: &mut Context<Self>) -> AnyElement {
        let Some(sending) = self.sending.iter().find(|sending| sending.id == id) else {
            return div().into_any_element();
        };
        let parts = sending.parts.clone();
        let reply = sending.reply.as_ref().map(|reply| author(&reply.author));
        self.mine(&id.to_string(), &parts, reply, None, cx)
            .opacity(0.6)
            .into_any_element()
    }

    /// What the person said, at the right.
    fn mine(
        &mut self,
        key: &str,
        parts: &[MessagePart],
        reply: Option<SharedString>,
        from: Option<&Sender>,
        cx: &mut Context<Self>,
    ) -> Div {
        let images = images_of(parts);
        let (text, mut names) = message_text(parts);
        // A folder a message names may be called as a Member is.
        let files = names.len();
        for name in self.named(&text) {
            if !names[..files].iter().any(|file| file.contains(&name.start)) {
                names.push(name);
            }
        }
        names.sort_by_key(|range| range.start);
        let tiles: Vec<AnyElement> = (0..images.len())
            .map(|at| self.image_tile(&images, at, cx))
            .collect();
        let id = SharedString::from(format!("group-mine-{key}"));
        v_flex()
            .w_full()
            .min_w_0()
            .items_end()
            .gap(rems(0.3125))
            .children(from.map(|from| sender_line(sender_name(from), cx)))
            .children(reply.map(|name| {
                let says = t!("group.reply_to", name = name);
                sender_line((Glyph::Reply, says.into()), cx)
            }))
            .when(!tiles.is_empty(), |this| {
                this.child(
                    h_flex()
                        .id(SharedString::from(format!("group-images-{key}")))
                        .max_w(relative(MOST))
                        .flex_wrap()
                        .justify_end()
                        .gap_2()
                        .children(tiles),
                )
            })
            .when(!text.trim().is_empty(), |this| {
                this.child(tinted(id, text, names, cx).max_w(relative(MOST)))
            })
    }

    /// Where `text` names Members.
    fn named(&self, text: &str) -> Vec<Range<usize>> {
        let found = mentions(text, self.names());
        found.into_iter().map(|mention| mention.range).collect()
    }

    fn render_mine(
        &mut self,
        id: u64,
        at: u64,
        message: &GroupMessage,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let from = Some(&message.from).filter(|from| !from.is_user_in_app());
        let reply = message.reply.as_ref().map(|reply| author(&reply.author));
        let group = SharedString::from(format!("group-entry-{id}"));
        let tools = self.render_tools(id, plain_text(&message.parts), cx);
        let time = time_of(at, cx);
        self.mine(&id.to_string(), &message.parts, reply, from, cx)
            .debug_selector(|| "group-mine".into())
            .group(group.clone())
            .children(undelivered(&message.undelivered, cx))
            .child(
                h_flex()
                    .h(rems(1.25))
                    .gap_1()
                    .invisible()
                    .group_hover(group, |style| style.visible())
                    .children(time)
                    .child(tools),
            )
            .into_any_element()
    }

    /// Who an entry is of, and when it was: a Member's name opens its Chat.
    fn render_head(
        &self,
        id: u64,
        at: u64,
        name: SharedString,
        pane: Option<PaneId>,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = cx.theme();
        let member = self.model.member(&name);
        let mark = match member {
            Some(member) => agent_mark(member.agent, theme.foreground),
            None => Icon::new(Glyph::Bot).text_color(theme.muted_foreground),
        };
        let member = member.map(|member| member.pane);
        let pane = pane.map(|pane| {
            div()
                .flex_none()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(format!("Pane {}", pane.as_u64()))
        });
        let named = div()
            .id(("group-author", id))
            .debug_selector(|| "group-author".into())
            .flex_none()
            .text_size(rems(0.8125))
            .font_weight(FontWeight::SEMIBOLD)
            .child(name)
            .when_some(member, |this, member| {
                this.role(Role::Button)
                    .cursor_pointer()
                    .hover(|style| style.underline())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_member(Some(member), window, cx)
                    }))
            });
        h_flex()
            .w_full()
            .min_w_0()
            .min_h(rems(1.25))
            .gap_1p5()
            .child(mark.size_3p5().flex_none())
            .child(named)
            .children(pane)
            .children(time_of(at, cx))
    }

    /// What a Member said, or an Agent from outside.
    fn render_said(
        &mut self,
        id: u64,
        at: u64,
        message: &GroupMessage,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let name = author(&message.from);
        let (text, _) = message_text(&message.parts);
        let linked = self.model.link_names(&text);
        let key = TextKey::of(&text_key(id));
        let state = self.texts.markdown(key, &linked, cx);
        let view = markdown_view(&state, &self.facts.places, cx);
        let reply = message.reply.as_ref().map(|reply| &reply.author);
        let reply = reply.filter(|author| author.kind != SenderKind::User);
        let reply = reply.map(|to| {
            div()
                .flex_none()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(t!("group.reply_to", name = author(to)))
        });
        let member = self.model.member(&name).map(|member| member.pane);
        let changed = message.changed.zip(member).map(|(changed, member)| {
            let files = match changed.files {
                1 => t!("chat.files.one", count = 1),
                files => t!("chat.files.other", count = files),
            };
            Button::new(("group-files", id))
                .debug_selector(|| "group-files".into())
                .outline()
                .small()
                .icon(Glyph::FileDiff)
                .label(files)
                .child(diff_stat(changed.stat, cx))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_member(Some(member), window, cx)
                }))
        });
        let group = SharedString::from(format!("group-entry-{id}"));
        let tools = self.render_tools(id, text, cx);
        v_flex()
            .debug_selector(|| "group-said".into())
            .group(group.clone())
            .w_full()
            .min_w_0()
            .gap_1()
            .child(
                self.render_head(id, at, name, message.pane, cx)
                    .children(reply)
                    .child(div().flex_1())
                    .child(
                        tools
                            .invisible()
                            .group_hover(group, |style| style.visible()),
                    ),
            )
            .child(view)
            .children(changed.map(|changed| h_flex().pt_1().child(changed)))
            .children(undelivered(&message.undelivered, cx))
            .into_any_element()
    }

    /// A Member's Turn came to nothing; the last time it did can be tried again.
    fn render_failed(
        &mut self,
        id: u64,
        at: u64,
        member: &str,
        detail: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let again = self.model.retries(id).map(|pane| {
            Button::new(("group-retry", id))
                .debug_selector(|| "group-retry".into())
                .flex_none()
                .outline()
                .small()
                .label(t!("chat.retry"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ask(ChatRequest::ContinueChat(actor(pane)), cx);
                }))
        });
        let detail = Some(detail).filter(|detail| !detail.is_empty());
        let title = t!("chat.turn.failed");
        v_flex()
            .debug_selector(|| "group-failed".into())
            .w_full()
            .min_w_0()
            .gap_1()
            .child(self.render_head(id, at, member.to_owned().into(), None, cx))
            .child(
                problem_box(&format!("group-{id}"), title, detail, Tone::Danger, cx)
                    .children(again),
            )
            .into_any_element()
    }

    /// Reply and Copy.
    fn render_tools(&self, id: u64, text: String, cx: &mut Context<Self>) -> Div {
        let copy = Clipboard::new(("group-copy", id))
            .xsmall()
            .tooltip(t!("chat.copy"))
            .accessibility_label(t!("chat.copy"));
        h_flex()
            .flex_none()
            .gap_0p5()
            .child(
                Button::new(("group-reply", id))
                    .debug_selector(|| "group-reply".into())
                    .ghost()
                    .xsmall()
                    .icon(Glyph::Reply)
                    .text_color(cx.theme().muted_foreground)
                    .tooltip(t!("group.reply"))
                    .accessibility_label(t!("group.reply"))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.reply_to(id, window, cx)),
                    ),
            )
            .when(!text.trim().is_empty(), |this| {
                this.child(dimmed(copy.value(text)))
            })
    }
}

fn images_of(parts: &[MessagePart]) -> Rc<[ChatImage]> {
    let images = parts.iter().filter_map(|part| match part {
        MessagePart::Image(image) => Some(image.clone()),
        _ => None,
    });
    images.collect()
}

fn time_of(at: u64, cx: &App) -> Option<Div> {
    let time = message_time(at, &jiff::ZonedDateTime::now())?;
    let time = div()
        .flex_none()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(time);
    Some(time)
}

/// Those a message does not reach any more.
fn undelivered(names: &[String], cx: &App) -> Option<Div> {
    let warning = cx.theme().warning;
    (!names.is_empty()).then(|| {
        h_flex()
            .debug_selector(|| "group-undelivered".into())
            .gap_1p5()
            .text_xs()
            .text_color(warning)
            .child(Icon::new(Glyph::TriangleAlert).size_3p5().flex_none())
            .child(t!("group.undelivered", names = list(names)))
    })
}

/// Names as a sentence has them one after another.
pub(super) fn list(names: &[String]) -> String {
    names.join(&t!("group.separator"))
}
