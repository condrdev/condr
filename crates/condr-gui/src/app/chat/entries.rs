//! The conversation's rows apart from steps and Requests (ADR 0115): messages at the right
//! on a tint, answers unframed, what an ended Turn folds into, the files it changed and how
//! it ended, and the lines between.

use super::device::{BY, actor};
use super::rows::{ChangedFile, Fold};
use super::texts::markdown_view;
use super::view::ChatView;
use crate::widgets::format::file_size_text;
use crate::widgets::git_marks::diff_stat;
use crate::widgets::spinner::spinner;
use condr_core::GitDiffStat;
use condr_core::chat::{
    self, ChatChoice, ChatHistory, ChatImage, Entry, EntryContent, EntryId, MarkerKind, MessageId,
    MessagePart, Origin, Sender, SenderKind, Turn, TurnId, TurnOutcome,
};
use condr_core::protocol::{ChatMessageRef, ChatRequest};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::base::SelectableText;
use gpui_kit::component::button::Button;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::marker::{Marker, MarkerContent, MarkerVariant};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::ops::Range;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

/// How far a subagent's own work stands in, for each level of it.
pub(super) const INDENT: f32 = 1.5;
/// The most files a Turn's card shows before it scrolls, in rems.
const FILES_MAX_HEIGHT: f32 = 14.;

pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |now| u64::try_from(now.as_millis()).unwrap_or(u64::MAX))
}

/// `3m 12s`, as a Turn's or a step's length is written.
pub(super) fn duration_text(ms: u64) -> String {
    let seconds = ms.div_ceil(1000);
    match seconds {
        0..60 => t!("chat.duration.seconds", seconds = seconds),
        60..3600 => t!(
            "chat.duration.minutes",
            minutes = seconds / 60,
            seconds = seconds % 60
        ),
        _ => t!(
            "chat.duration.hours",
            hours = seconds / 3600,
            minutes = seconds % 3600 / 60
        ),
    }
    .into_owned()
}

/// How long a Turn took, or has taken by now.
// shortcut: now is this machine's clock and the start the Device's, so a Device whose clock
// is off shows a wrong time until the Turn ends; send the elapsed time if that is met.
fn turn_duration(turn: &Turn) -> Option<u64> {
    Some(
        turn.ended_at
            .unwrap_or_else(now_ms)
            .saturating_sub(turn.started_at?),
    )
}

/// Who did something, and the mark that goes with it.
pub(super) fn sender_name(sender: &Sender) -> (Glyph, SharedString) {
    let (icon, name) = match sender.kind {
        SenderKind::User => (
            Glyph::SquareTerminal,
            match sender.origin {
                Origin::Cli => t!("chat.sender.cli"),
                _ => t!("chat.sender.user"),
            },
        ),
        SenderKind::Agent => (Glyph::Bot, t!("chat.sender.agent")),
        SenderKind::TeamMember => (Glyph::UserRoundGroup, t!("chat.sender.member")),
        SenderKind::Condr => (Glyph::Clock, t!("chat.sender.condr")),
        SenderKind::Unknown => (Glyph::CircleQuestionMark, t!("chat.sender.unknown")),
    };
    let name = sender
        .name
        .clone()
        .map_or_else(|| name.into_owned().into(), SharedString::from);
    (icon, name)
}

/// A message's words, its files by name and its references as written, and where those are.
fn message_text(parts: &[MessagePart]) -> (String, Vec<Range<usize>>) {
    let mut text = String::new();
    let mut names = Vec::new();
    for part in parts {
        let start = text.len();
        match part {
            MessagePart::Text(part) => {
                text.push_str(part);
                continue;
            }
            MessagePart::Reference { path, .. } => {
                text.push('@');
                text.push_str(path.as_str());
            }
            MessagePart::File(path) => text.push_str(file_name(path)),
            MessagePart::Image(_) => continue,
        }
        names.push(start..text.len());
    }
    (text, names)
}

pub(super) fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|name| !name.is_empty())
        .unwrap_or(path)
}

impl ChatView {
    fn dim_line(&self, cx: &App) -> Div {
        h_flex()
            .gap_1p5()
            .min_w_0()
            .text_size(rems(0.8125))
            .text_color(cx.theme().muted_foreground)
    }

    /// An earlier page on its way, or why it did not come.
    pub(super) fn render_earlier(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(reason) = &self.earlier_failed else {
            return self
                .dim_line(cx)
                .w_full()
                .justify_center()
                .child(spinner(cx.theme().muted_foreground).size_3p5())
                .child(t!("chat.history.loading"))
                .into_any_element();
        };
        let title = t!("chat.history.not_loaded");
        problem_box("earlier", title, Some(reason.to_string()), Tone::Danger, cx)
            .debug_selector(|| "chat-earlier-failed".into())
            .child(
                Button::new("chat-earlier-again")
                    .debug_selector(|| "chat-earlier-again".into())
                    .flex_none()
                    .outline()
                    .small()
                    .label(t!("chat.retry"))
                    .on_click(cx.listener(|this, _, _, cx| this.retry_earlier(cx))),
            )
            .into_any_element()
    }

    /// Why there is nothing before what is here.
    pub(super) fn render_history_note(&self, cx: &App) -> AnyElement {
        let ChatHistory::Unreadable(reason) = &self.model.state().history else {
            return separator(t!("chat.history.dropped").into_owned());
        };
        let reason = Some(reason.clone()).filter(|reason| !reason.is_empty());
        let title = t!("chat.history.unreadable");
        problem_box("history", title, reason, Tone::Warning, cx)
            .debug_selector(|| "chat-history-unreadable".into())
            .into_any_element()
    }

    pub(super) fn render_marker(&self, id: &EntryId, _: &App) -> AnyElement {
        let Some(Entry {
            content: EntryContent::Marker(marker),
            ..
        }) = self.model.entry(id)
        else {
            return div().into_any_element();
        };
        separator(self.marker_line(marker))
    }

    /// What happened, and who did it when that was not the user in an app.
    fn marker_line(&self, marker: &chat::Marker) -> String {
        let text = marker.text.trim();
        let by = marker.by.as_ref().map(|by| sender_name(by).1);
        let offer = self.model.offer();
        let label = |choices: &[ChatChoice]| {
            let choice = choices.iter().find(|choice| choice.id == text);
            choice.map_or(text, |choice| &choice.label).to_owned()
        };
        let line = match (marker.kind, by) {
            (MarkerKind::ModeChanged, by) => {
                let mode = label(&offer.modes);
                match by {
                    Some(name) => t!("chat.marker.mode_by", mode = mode, name = name),
                    None => t!("chat.marker.mode", mode = mode),
                }
            }
            (MarkerKind::EffortChanged, by) => {
                let model = self.current_model();
                let effort = label(model.map_or(&[], |model| &model.efforts));
                match by {
                    Some(name) => t!("chat.marker.effort_by", effort = effort, name = name),
                    None => t!("chat.marker.effort", effort = effort),
                }
            }
            (MarkerKind::ModelChanged, by) => {
                let model = offer.models.iter().find(|model| model.id == text);
                let model = model.map_or(text, |model| &model.label);
                match by {
                    Some(name) => t!("chat.marker.model_by", model = model, name = name),
                    None => t!("chat.marker.model", model = model),
                }
            }
            (MarkerKind::FolderTrusted, Some(name)) => t!("chat.marker.trusted_by", name = name),
            (MarkerKind::FolderTrusted, None) => t!("chat.marker.trusted"),
            (MarkerKind::Interrupted, Some(name)) => t!("chat.marker.interrupted_by", name = name),
            (MarkerKind::Notice, _) => return marker.text.clone(),
            (kind, _) => {
                let line = match kind {
                    MarkerKind::Compacted => t!("chat.marker.compacted"),
                    MarkerKind::Interrupted => t!("chat.marker.interrupted"),
                    MarkerKind::ProcessLost => {
                        t!("chat.marker.process_lost", agent = self.facts.agent.label())
                    }
                    _ => t!("chat.marker.failed"),
                };
                if !text.is_empty() {
                    return format!("{line} · {text}");
                }
                line
            }
        };
        line.into_owned()
    }

    /// One this build does not know: what its Agent calls it.
    pub(super) fn render_unknown(&self, id: &EntryId, cx: &App) -> AnyElement {
        let Some(entry) = self.model.entry(id) else {
            return div().into_any_element();
        };
        let kind = match &entry.content {
            EntryContent::Unknown { kind } => kind.as_str(),
            _ => "",
        };
        let text = if entry.summary.is_empty() {
            kind
        } else {
            entry.summary.as_str()
        };
        self.dim_line(cx)
            .debug_selector(|| "chat-unknown".into())
            .child(Icon::new(Glyph::Puzzle).size_3p5().flex_none())
            .child(div().flex_none().child(t!("chat.unknown")))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(rems(0.75))
                    .child(text.to_owned()),
            )
            .into_any_element()
    }

    pub(super) fn render_user(&mut self, id: &EntryId, cx: &mut Context<Self>) -> AnyElement {
        let Some(Entry {
            content: EntryContent::User(user),
            cut,
            ..
        }) = self.model.entry(id)
        else {
            return div().into_any_element();
        };
        let (user, cut) = (user.clone(), *cut);
        let sender = user
            .sender
            .as_ref()
            .filter(|sender| !sender.is_user_in_app());
        let pane = self.pane;
        self.message(id.as_str(), &user.parts, sender, cx)
            .when_some(cut, |this, cut| this.child(cut_note(cut, cx)))
            .when(user.unconfirmed, |this| {
                this.child(
                    h_flex()
                        .gap_1p5()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(
                            Icon::new(Glyph::CircleAlert)
                                .size_3p5()
                                .text_color(cx.theme().warning),
                        )
                        .child(t!("chat.message.unconfirmed"))
                        .when_some(user.id, |this, id| {
                            this.child(
                                Button::new(SharedString::from(format!("chat-resend-{id}")))
                                    .debug_selector(|| "chat-resend".into())
                                    .outline()
                                    .xsmall()
                                    .label(t!("chat.message.resend"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.ask(
                                            ChatRequest::ResendChatMessage(ChatMessageRef {
                                                pane,
                                                id,
                                                by: BY,
                                            }),
                                            cx,
                                        );
                                    })),
                            )
                        }),
                )
            })
            .into_any_element()
    }

    /// A message the Server has not answered yet.
    pub(super) fn render_sending(&mut self, id: MessageId, cx: &mut Context<Self>) -> AnyElement {
        let Some(sending) = self.sending.iter().find(|sending| sending.id == id) else {
            return div().into_any_element();
        };
        let parts = sending.parts.clone();
        self.message(&id.to_string(), &parts, None, cx)
            .opacity(0.6)
            .into_any_element()
    }

    /// A message at the right: who sent it when that was not the user here, its images, then
    /// its words on a tint.
    fn message(
        &mut self,
        key: &str,
        parts: &[MessagePart],
        sender: Option<&Sender>,
        cx: &mut Context<Self>,
    ) -> Div {
        let images: Vec<ChatImage> = parts
            .iter()
            .filter_map(|part| match part {
                MessagePart::Image(image) => Some(image.clone()),
                _ => None,
            })
            .collect();
        let images: Vec<AnyElement> = images
            .iter()
            .map(|image| self.image_chip(image, cx))
            .collect();
        let (text, names) = message_text(parts);
        let theme = cx.theme();
        let named = HighlightStyle {
            color: Some(theme.link),
            ..HighlightStyle::default()
        };
        let width = relative(if self.is_narrow() { 0.94 } else { 0.82 });
        v_flex()
            .w_full()
            .min_w_0()
            .items_end()
            .gap(rems(0.3125))
            .when_some(sender, |this, sender| {
                let (icon, name) = sender_name(sender);
                this.child(
                    h_flex()
                        .debug_selector(|| "chat-sender".into())
                        .gap_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(icon).size_3())
                        .child(name),
                )
            })
            .when(!images.is_empty(), |this| {
                this.child(
                    h_flex()
                        .max_w(width)
                        .flex_wrap()
                        .justify_end()
                        .gap_1p5()
                        .children(images),
                )
            })
            .when(!text.trim().is_empty(), |this| {
                this.child(
                    div()
                        .debug_selector(|| "chat-message".into())
                        .max_w(width)
                        .min_w_0()
                        .px(rems(0.8125))
                        .py_2()
                        .rounded(px(10.))
                        .bg(theme.secondary)
                        .child(
                            SelectableText::new(
                                SharedString::from(format!("chat-user-{key}")),
                                text,
                            )
                            .highlights(names.into_iter().map(|range| (range, named))),
                        ),
                )
            })
    }

    pub(super) fn render_answer(
        &mut self,
        id: &EntryId,
        depth: u8,
        last: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(Entry {
            content: EntryContent::Answer { text },
            cut,
            ..
        }) = self.model.entry(id)
        else {
            return div().into_any_element();
        };
        let (text, cut) = (SharedString::from(text.clone()), *cut);
        let state = self
            .texts
            .markdown(id.as_str().to_owned().into(), &text, cx);
        let view = markdown_view(&state, &self.facts.places, self.facts.code_font_size, cx);
        let copy = Clipboard::new(SharedString::from(format!("chat-copy-{id}")))
            .xsmall()
            .tooltip(t!("chat.copy"))
            .accessibility_label(t!("chat.copy"))
            .value(text);
        let group = SharedString::from(format!("chat-answer-{id}"));
        div()
            .debug_selector(|| "chat-answer".into())
            .group(group.clone())
            .relative()
            .w_full()
            .min_w_0()
            .pl(rems(INDENT * f32::from(depth)))
            .child(view)
            .children(cut.map(|cut| cut_note(cut, cx)))
            .map(|this| {
                if last {
                    this.child(h_flex().pt_1().child(copy))
                } else {
                    // One on the way to the answer has it while the pointer is on it.
                    this.child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .rounded(cx.theme().radius)
                            .bg(cx.theme().background)
                            .invisible()
                            .group_hover(group, |style| style.visible())
                            .child(copy),
                    )
                }
            })
            .into_any_element()
    }

    /// The one line an ended Turn's steps fold into.
    pub(super) fn render_fold(
        &self,
        id: &TurnId,
        steps: usize,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let took = self
            .model
            .turn(id)
            .and_then(turn_duration)
            .map(duration_text);
        let text = match (took, steps) {
            (Some(took), 1) => t!("chat.steps.timed.one", time = took, count = 1),
            (Some(took), _) => t!("chat.steps.timed.other", time = took, count = steps),
            (None, 1) => t!("chat.steps.one", count = 1),
            (None, _) => t!("chat.steps.other", count = steps),
        };
        let fold = Fold::Turn(id.clone());
        let theme = cx.theme();
        let hover = theme.foreground;
        self.dim_line(cx)
            .id(SharedString::from(format!("chat-fold-{id}")))
            .debug_selector(|| "chat-fold".into())
            .role(Role::Button)
            .aria_expanded(open)
            .w_full()
            .pb_2()
            .border_b_1()
            .border_color(theme.border)
            .cursor_pointer()
            .hover(move |style| style.text_color(hover))
            .child(text)
            .child(chevron(open))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(fold.clone(), !open, cx)))
            .into_any_element()
    }

    /// The files a Turn changed, each opening its diff.
    pub(super) fn render_files(
        &self,
        turn: &TurnId,
        files: &Rc<[ChangedFile]>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let total = files
            .iter()
            .fold(GitDiffStat::default(), |sum, file| GitDiffStat {
                added: sum.added.saturating_add(file.stat.added),
                deleted: sum.deleted.saturating_add(file.stat.deleted),
            });
        let title = if files.len() == 1 {
            t!("chat.files.one", count = 1)
        } else {
            t!("chat.files.other", count = files.len())
        };
        let hover = theme.list_hover;
        let rows = files.iter().enumerate().map(|(ix, file)| {
            let target = self.facts.places.file(&file.path);
            h_flex()
                .id(SharedString::from(format!("chat-file-{turn}-{ix}")))
                .debug_selector(|| "chat-changed-file".into())
                .w_full()
                .px_2p5()
                .py_1p5()
                .gap_2()
                .child(path_text(&file.path, cx).flex_1())
                .child(diff_stat(file.stat, cx))
                .when_some(target, |this, target| {
                    this.role(Role::Button)
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.show_diff(target.clone(), window, cx)
                        }))
                })
        });
        v_flex()
            .debug_selector(|| "chat-files".into())
            .w_full()
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius_lg)
            .text_size(rems(0.8125))
            .child(
                h_flex()
                    .px_2p5()
                    .py_1p5()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(Icon::new(Glyph::FileDiff).size_3p5().flex_none())
                    .child(title)
                    .child(diff_stat(total, cx)),
            )
            .child(
                div()
                    .max_h(rems(FILES_MAX_HEIGHT))
                    .overflow_y_scrollbar()
                    .children(rows),
            )
            .into_any_element()
    }

    /// Whether the last Turn has its own Retry or Continue, which the paused queue's would
    /// say again.
    pub(super) fn turn_goes_on(&self) -> bool {
        self.running_turn().is_none()
            && self
                .model
                .turns()
                .last()
                .is_some_and(|turn| matches!(turn.outcome, TurnOutcome::Failed | TurnOutcome::Lost))
    }

    /// How a Turn ended, unless it just completed.
    pub(super) fn render_outcome(
        &self,
        id: &TurnId,
        last: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(turn) = self.model.turn(id) else {
            return div().into_any_element();
        };
        let detail = turn.detail.clone().filter(|detail| !detail.is_empty());
        let (title, detail, action) = match turn.outcome {
            TurnOutcome::Interrupted => {
                // The marker of who did it has no row of its own once the Turn has ended.
                let by = self
                    .model
                    .entries()
                    .iter()
                    .rev()
                    .find_map(|entry| match &entry.content {
                        EntryContent::Marker(marker)
                            if marker.kind == MarkerKind::Interrupted
                                && entry.turn.as_ref() == Some(id) =>
                        {
                            marker.by.as_ref()
                        }
                        _ => None,
                    });
                let line = match by {
                    Some(by) => t!("chat.marker.interrupted_by", name = sender_name(by).1),
                    None => t!("chat.marker.interrupted"),
                };
                return separator(match turn_duration(turn) {
                    Some(took) => format!("{line} · {}", duration_text(took)),
                    None => line.into_owned(),
                });
            }
            TurnOutcome::Failed => (t!("chat.turn.failed"), detail, Some(t!("chat.retry"))),
            TurnOutcome::Lost => (
                t!("chat.turn.lost"),
                if turn.cut_by_restart {
                    Some(t!("chat.turn.server_restarted").into_owned())
                } else {
                    detail
                },
                Some(t!("chat.continue")),
            ),
            TurnOutcome::Unknown | TurnOutcome::Running | TurnOutcome::Completed => {
                (t!("chat.turn.unknown"), detail, None)
            }
        };
        let action = action.filter(|_| last).map(|label| {
            Button::new("chat-turn-goes-on")
                .debug_selector(|| "chat-turn-goes-on".into())
                .outline()
                .small()
                .label(label)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ask(ChatRequest::ContinueChat(actor(this.pane)), cx);
                }))
        });
        problem_box(id.as_str(), title, detail, Tone::Danger, cx)
            .debug_selector(|| "chat-turn-problem".into())
            .children(action)
            .into_any_element()
    }

    /// The Turn under way, and how long it has been.
    pub(super) fn render_running(&self, id: &TurnId, cx: &App) -> AnyElement {
        let took = self
            .model
            .turn(id)
            .and_then(turn_duration)
            .map(duration_text);
        self.dim_line(cx)
            .debug_selector(|| "chat-running".into())
            .pt_1()
            .child(spinner(cx.theme().warning).size_3p5())
            .children(took)
            .into_any_element()
    }
}

/// A line of its own in the conversation.
fn separator(text: String) -> AnyElement {
    Marker::new()
        .with_variant(MarkerVariant::Separator)
        .content(MarkerContent::new().text(text))
        .text_xs()
        .into_any_element()
}

/// Which way a row that opens points.
pub(super) fn chevron(open: bool) -> Icon {
    Icon::new(if open {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    })
    .size_3p5()
    .flex_none()
    .opacity(0.6)
}

/// A path in the code font, its directories giving way before its name.
pub(super) fn path_text(path: &str, cx: &App) -> Div {
    let (directory, name) = match path.rfind(['/', '\\']) {
        Some(at) if at + 1 < path.len() => path.split_at(at + 1),
        _ => ("", path),
    };
    h_flex()
        .min_w_0()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(rems(0.75))
        .when(!directory.is_empty(), |this| {
            this.child(div().min_w_0().truncate().child(directory.to_owned()))
        })
        .child(div().flex_none().child(name.to_owned()))
}

/// Says how long a text was that the Server cut.
pub(super) fn cut_note(whole: u64, cx: &App) -> AnyElement {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(t!(
            "chat.cut",
            size = file_size_text(usize::try_from(whole).unwrap_or(usize::MAX))
        ))
        .into_any_element()
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::app) enum Tone {
    Warning,
    Danger,
}

/// What went wrong, in a frame of its colour: a title, and below it the words of the CLI or
/// the system. What can be done comes after. `id` tells it from any other in its Pane.
pub(in crate::app) fn problem_box(
    id: &str,
    title: impl Into<SharedString>,
    detail: Option<String>,
    tone: Tone,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let (color, icon) = match tone {
        Tone::Warning => (theme.warning, Glyph::TriangleAlert),
        Tone::Danger => (theme.danger, Glyph::CircleAlert),
    };
    h_flex()
        .w_full()
        .min_w_0()
        .items_start()
        .gap_2p5()
        .px_3()
        .py(rems(0.5625))
        .border_1()
        .border_color(color.opacity(0.55))
        .rounded(theme.radius)
        .text_size(rems(0.8125))
        .child(
            Icon::new(icon)
                .size_4()
                .flex_none()
                .mt(rems(0.125))
                .text_color(color),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().font_medium().child(title.into()))
                .children(detail.map(|detail| {
                    div()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(rems(0.75))
                        .text_color(theme.muted_foreground)
                        .child(SelectableText::new(
                            SharedString::from(format!("problem-{id}")),
                            detail,
                        ))
                })),
        )
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would shadow the standard one.
    use super::{duration_text, message_text};
    use condr_core::chat::{ChatImage, MessagePart};

    #[test]
    fn a_duration_drops_what_is_too_small_to_matter() {
        assert_eq!(duration_text(0), "0s");
        assert_eq!(duration_text(200), "1s");
        assert_eq!(duration_text(48_000), "48s");
        assert_eq!(duration_text(192_000), "3m 12s");
        assert_eq!(duration_text(3_900_000), "1h 5m");
    }

    #[test]
    fn a_message_reads_as_written_with_its_files_by_name() {
        let parts = [
            MessagePart::Image(ChatImage {
                id: "a".into(),
                mime: "image/png".into(),
                name: None,
                bytes: 1,
            }),
            MessagePart::Text("compare ".into()),
            MessagePart::Reference {
                path: "src/app.rs".into(),
                folder: false,
            },
            MessagePart::Text(" with ".into()),
            MessagePart::File("/tmp/notes.md".into()),
        ];
        let (text, names) = message_text(&parts);
        assert_eq!(text, "compare @src/app.rs with notes.md");
        let named: Vec<_> = names.into_iter().map(|range| &text[range]).collect();
        assert_eq!(named, ["@src/app.rs", "notes.md"]);
    }
}
