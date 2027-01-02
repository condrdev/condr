//! The conversation's rows apart from steps and Requests (ADR 0115): messages at the right
//! on a tint, answers unframed, the files a Turn changed and how it ended, and the lines
//! between.

use super::device::actor;
use super::host::Host;
use super::texts::{TextKey, markdown_view};
use super::view::ChatView;
use crate::app::left_sidebar::working_dot;
use crate::widgets::format::{file_size_text, message_time};
use crate::widgets::git_marks::diff_stat;
use crate::widgets::problem_box::{Tone, problem_box};
use crate::widgets::spinner::spinner;
use condr_client::chat::ChangedFile;
use condr_core::chat::{
    self, ChatChoice, ChatHistory, ChatImage, Entry, EntryContent, EntryId, FAST_SPEED, MarkerKind,
    MessageId, MessagePart, Origin, STANDARD_SPEED, Sender, SenderKind, Turn, TurnId, TurnOutcome,
    plain_text,
};
use condr_core::group::{read_wake, said_parts};
use condr_core::protocol::{ChatMessageRef, ChatRequest};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::base::SelectableText;
use gpui_kit::component::button::Button;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::marker::{Marker, MarkerContent, MarkerVariant};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

/// How far a subagent's own work stands in, for each level of it.
pub(super) const INDENT: f32 = 1.5;
/// The most files a Turn's card shows before it scrolls, in rems.
const FILES_MAX_HEIGHT: f32 = 14.;

/// Kit's copy button takes no color, so its opacity brings it to the secondary one of the
/// line it is on.
pub(super) fn dimmed(copy: Clipboard) -> Div {
    div()
        .opacity(0.6)
        .hover(|style| style.opacity(1.))
        .child(copy)
}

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

/// How a Turn ended and how long it took.
fn timed(outcome: Cow<'_, str>, turn: &Turn) -> String {
    match turn_duration(turn).filter(|_| turn.ended_at.is_some()) {
        Some(took) => format!("{outcome} · {}", duration_text(took)),
        None => outcome.into_owned(),
    }
}

/// How long a Turn took and when it ended, where its outcome does not say so: some Agents
/// record neither.
fn end_text(turn: &Turn) -> Option<String> {
    let ended = turn
        .ended_at
        .filter(|_| turn.outcome == TurnOutcome::Completed)?;
    let took = turn_duration(turn).map(duration_text);
    let at = message_time(ended, &jiff::ZonedDateTime::now());
    let parts: Vec<String> = took.into_iter().chain(at).collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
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
pub(super) fn message_text(parts: &[MessagePart]) -> (String, Vec<Range<usize>>) {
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

/// A message in one text: of what a group chat gave its Member, only what was said to it.
pub(super) fn said_text(parts: &[MessagePart]) -> String {
    plain_text(&said_parts(parts))
}

pub(super) fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|name| !name.is_empty())
        .unwrap_or(path)
}

impl ChatView {
    pub(super) fn dim_line(&self, cx: &App) -> Div {
        dim_line(cx)
    }

    pub(super) fn render_earlier(&self, cx: &mut Context<Self>) -> AnyElement {
        earlier(self.earlier_failed.as_ref(), Self::retry_earlier, cx)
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
            (MarkerKind::SpeedChanged, by) => match (text, by) {
                (FAST_SPEED, Some(name)) => t!("chat.marker.fast_on_by", name = name),
                (FAST_SPEED, None) => t!("chat.marker.fast_on"),
                (STANDARD_SPEED, Some(name)) => t!("chat.marker.fast_off_by", name = name),
                (STANDARD_SPEED, None) => t!("chat.marker.fast_off"),
                _ => return text.to_owned(),
            },
            (MarkerKind::UltracodeChanged, by) => match (text == "on", by) {
                (true, Some(name)) => t!("chat.marker.ultracode_on_by", name = name),
                (true, None) => t!("chat.marker.ultracode_on"),
                (false, Some(name)) => t!("chat.marker.ultracode_off_by", name = name),
                (false, None) => t!("chat.marker.ultracode_off"),
            },
            // What Claude Code names; the rest is shown as it came.
            (MarkerKind::FastUnavailable, _) if text == "free" => t!("chat.marker.fast_free"),
            (MarkerKind::FastUnavailable, _) if text == "extra_usage_disabled" => {
                t!("chat.marker.fast_no_credits")
            }
            (MarkerKind::FastUnavailable, _) if text == "preference" => {
                t!("chat.marker.fast_not_allowed")
            }
            (MarkerKind::FolderTrusted, Some(name)) => t!("chat.marker.trusted_by", name = name),
            (MarkerKind::FolderTrusted, None) => t!("chat.marker.trusted"),
            (MarkerKind::Interrupted, Some(name)) => t!("chat.marker.interrupted_by", name = name),
            (MarkerKind::StepStopped, by) => {
                let line = match by {
                    Some(name) => t!("chat.marker.step_stopped_by", name = name),
                    None => t!("chat.marker.step_stopped"),
                };
                return format!("{line} · {text}");
            }
            (MarkerKind::Notice, _) => return marker.text.clone(),
            (kind, _) => {
                let line = match kind {
                    MarkerKind::Compacted => t!("chat.marker.compacted"),
                    MarkerKind::Interrupted => t!("chat.marker.interrupted"),
                    MarkerKind::FastUnavailable => t!("chat.marker.fast_unavailable"),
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
            .child(div().min_w_0().truncate().child(text.to_owned()))
            .into_any_element()
    }

    pub(super) fn render_user(
        &mut self,
        id: &EntryId,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
        let group = SharedString::from(format!("chat-message-{id}"));
        let actions = self.render_message_actions(id, group.clone(), cx);
        let message = match read_wake(&user.parts) {
            Some(said) => {
                let said = said.into_iter().enumerate().map(|(ix, said)| {
                    let from = match said.from.as_str() {
                        "user" => t!("group.from_you"),
                        name => t!("group.from", name = name),
                    };
                    let from = Some((Glyph::UserRoundGroup, from.into()));
                    self.message(&format!("{id}-{ix}"), &said.parts, from, window, cx)
                });
                let said: Vec<Div> = said.collect();
                v_flex().w_full().items_end().gap_2().children(said)
            }
            None => {
                let from = sender.map(sender_name);
                self.message(id.as_str(), &user.parts, from, window, cx)
            }
        };
        message
            .group(group)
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
                                            }),
                                            cx,
                                        );
                                    })),
                            )
                        }),
                )
            })
            .children(actions)
            .into_any_element()
    }

    /// A message the Server has not answered yet, or whose place in the conversation the
    /// Agent is on its way to.
    pub(super) fn render_sending(
        &mut self,
        id: MessageId,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sending = self.sending.iter().find(|sending| sending.id == id);
        let replacing = self.model.replacing().filter(|message| message.id == id);
        let (parts, sender) = match (sending, replacing) {
            (Some(sending), _) => (sending.parts.clone(), None),
            (_, Some(message)) => (message.parts.clone(), Some(message.sender.clone())),
            _ => return div().into_any_element(),
        };
        let sender = sender.filter(|sender| !sender.is_user_in_app());
        let from = sender.as_ref().map(sender_name);
        self.message(&id.to_string(), &parts, from, window, cx)
            .opacity(0.6)
            .into_any_element()
    }

    /// A message at the right: who sent it when that was not the user here, its images, then
    /// its words on a tint.
    fn message(
        &mut self,
        key: &str,
        parts: &[MessagePart],
        from: Option<(Glyph, SharedString)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let images: Vec<ChatImage> = parts
            .iter()
            .filter_map(|part| match part {
                MessagePart::Image(image) => Some(image.clone()),
                _ => None,
            })
            .collect();
        let wide = if self.is_narrow() { 0.94 } else { 0.82 };
        let room = self.column_width(window) * wide;
        let images = self.image_strip(key, images, room, true, cx);
        let (text, names) = message_text(parts);
        let width = relative(wide);
        v_flex()
            .w_full()
            .min_w_0()
            .items_end()
            .gap(rems(0.3125))
            .children(from.map(|from| sender_line(from, cx)))
            .children(images.map(|images| div().w(width).child(images)))
            .when(!text.trim().is_empty(), |this| {
                let id = SharedString::from(format!("chat-user-{key}"));
                this.child(tinted(id, text, names, cx).max_w(width))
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
            turn,
            ..
        }) = self.model.entry(id)
        else {
            return div().into_any_element();
        };
        let cut = *cut;
        let turn = turn.as_ref().filter(|_| last);
        let end = turn.and_then(|turn| end_text(self.model.turn(turn)?));
        let fork = turn.cloned();
        let fork = fork.and_then(|turn| self.render_fork(&turn, cx));
        let state = self.texts.markdown(TextKey::of(id), text, cx);
        let view = markdown_view(&state, &self.facts.places, cx);
        let copy = Clipboard::new(SharedString::from(format!("chat-copy-{id}")))
            .xsmall()
            .tooltip(t!("chat.copy"))
            .accessibility_label(t!("chat.copy"))
            .value_fn({
                let (view, id) = (cx.weak_entity(), id.clone());
                move |_, cx| {
                    let text = view.read_with(cx, |this, _| {
                        let text = this.model.entry(&id).and_then(Entry::growing_text);
                        text.cloned().unwrap_or_default()
                    });
                    text.unwrap_or_default().into()
                }
            });
        let copy = dimmed(copy);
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
                    let end = end.map(|end| {
                        div()
                            .debug_selector(|| "chat-turn-end".into())
                            .pl_1()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(end)
                    });
                    let foot = h_flex().pt_1().gap_0p5();
                    this.child(foot.child(copy).children(fork).children(end))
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

    /// The files a Turn changed, each opening its diff.
    pub(super) fn render_files(
        &self,
        turn: &TurnId,
        files: &Rc<[ChangedFile]>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let total = files.iter().map(|file| file.stat).sum();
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
                .child(path_text(&file.path).flex_1())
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
            .text_size(rems(0.875))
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

    /// How a Turn ended, unless it just completed.
    pub(super) fn render_outcome(
        &self,
        id: &TurnId,
        goes_on: bool,
        marker: Option<&EntryId>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(turn) = self.model.turn(id) else {
            return div().into_any_element();
        };
        let detail = turn.detail.clone().filter(|detail| !detail.is_empty());
        let (title, detail, action) = match turn.outcome {
            TurnOutcome::Interrupted => {
                let marker = marker.and_then(|id| self.model.entry(id));
                let by = marker.and_then(|entry| match &entry.content {
                    EntryContent::Marker(marker) => marker.by.as_ref(),
                    _ => None,
                });
                let line = match by {
                    Some(by) => t!("chat.marker.interrupted_by", name = sender_name(by).1),
                    None => t!("chat.marker.interrupted"),
                };
                return separator(timed(line, turn));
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
        let action = action.filter(|_| goes_on).map(|label| {
            Button::new("chat-turn-goes-on")
                .debug_selector(|| "chat-turn-goes-on".into())
                .outline()
                .small()
                .label(label)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ask(ChatRequest::ContinueChat(actor(this.pane)), cx);
                }))
        });
        problem_box(id.as_str(), timed(title, turn), detail, Tone::Danger, cx)
            .debug_selector(|| "chat-turn-problem".into())
            .children(action)
            .into_any_element()
    }

    /// The Turn under way, and how long it has been; it stands still while a Request holds
    /// it up.
    pub(super) fn render_running(&self, id: &TurnId, cx: &App) -> AnyElement {
        let took = self
            .model
            .turn(id)
            .and_then(turn_duration)
            .map(duration_text);
        self.dim_line(cx)
            .debug_selector(|| "chat-running".into())
            // As a step's line.
            .gap_2()
            .pt_1()
            .child(if self.model.is_held() {
                Icon::new(Glyph::Clock).size_3p5().into_any_element()
            } else {
                running_mark(cx)
            })
            .children(took)
            .into_any_element()
    }
}

pub(super) fn dim_line(cx: &App) -> Div {
    h_flex()
        .gap_1p5()
        .min_w_0()
        .text_size(rems(0.8125))
        .text_color(cx.theme().muted_foreground)
}

/// An earlier page on its way, or why it did not come, which `retry` asks for again.
pub(super) fn earlier<H: Host>(
    failed: Option<&SharedString>,
    retry: fn(&mut H, &mut Context<H>),
    cx: &mut Context<H>,
) -> AnyElement {
    let Some(reason) = failed else {
        return dim_line(cx)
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
                .on_click(cx.listener(move |this, _, _, cx| retry(this, cx))),
        )
        .into_any_element()
}

/// Who sent a message, over it.
pub(super) fn sender_line((icon, name): (Glyph, SharedString), cx: &App) -> Div {
    h_flex()
        .debug_selector(|| "chat-sender".into())
        .gap_1()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(icon).size_3())
        .child(name)
}

/// A message's words on a tint, where `names` are in them told apart.
pub(super) fn tinted(id: SharedString, text: String, names: Vec<Range<usize>>, cx: &App) -> Div {
    let theme = cx.theme();
    let named = HighlightStyle {
        color: Some(theme.link),
        ..HighlightStyle::default()
    };
    div()
        .debug_selector(|| "chat-message".into())
        .min_w_0()
        .px(rems(0.8125))
        .py_2()
        .rounded(px(10.))
        .bg(theme.secondary)
        .child(
            SelectableText::new(id, text).highlights(names.into_iter().map(|range| (range, named))),
        )
}

/// A line of its own in the conversation.
pub(super) fn separator(text: String) -> AnyElement {
    Marker::new()
        .with_variant(MarkerVariant::Separator)
        .content(MarkerContent::new().text(text))
        .text_xs()
        .into_any_element()
}

/// The sidebar's dot of an Agent at work, in an icon's place.
pub(super) fn running_mark(cx: &App) -> AnyElement {
    h_flex()
        .size_3p5()
        .flex_none()
        .justify_center()
        .child(working_dot(cx.theme().warning))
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

/// A path, its first directories giving way before its name.
pub(super) fn path_text(path: &str) -> Div {
    div()
        .min_w_0()
        .text_size(rems(0.875))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_start()
        .child(path.to_owned())
}

/// Says how long a text was that the Server cut.
pub(super) fn cut_note(whole: u64, cx: &App) -> AnyElement {
    note(t!("chat.cut", size = whole_size(whole)), cx)
}

/// The same of a command's output, which has its end.
pub(super) fn cut_start_note(whole: u64, cx: &App) -> AnyElement {
    note(t!("chat.cut_start", size = whole_size(whole)), cx)
}

fn whole_size(whole: u64) -> String {
    file_size_text(usize::try_from(whole).unwrap_or(usize::MAX))
}

fn note(text: Cow<'static, str>, cx: &App) -> AnyElement {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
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
