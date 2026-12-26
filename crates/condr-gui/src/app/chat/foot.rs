//! What stands below the conversation (ADR 0115): a problem of the whole Chat, the messages
//! that wait in the queue, and the composer, or a question's form in its place.

use super::composer::FRAME_RADIUS;
use super::device::actor;
use super::entries::sender_name;
use super::view::ChatView;
use condr_core::chat::{MessageId, PauseReason, QueuedMessage, plain_text};
use condr_core::protocol::{ChatMessageRef, ChatRequest};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

/// The most of the queue that is seen at once, in rems.
const QUEUE_MAX_HEIGHT: f32 = 10.;

impl ChatView {
    pub(super) fn render_foot(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let foot = self.render_writing(window, cx);
        self.column(foot, window)
            .debug_selector(|| "chat-foot".into())
            .flex_none()
            .pt_1p5()
            .pb_2()
            .into_any_element()
    }

    /// The composer with all that belongs to it, or what is in its place.
    pub(super) fn render_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let problem = self.render_problem(cx);
        let column = v_flex()
            .w_full()
            .min_w_0()
            .when_some(problem, |this, problem| {
                this.child(div().w_full().pb_2().child(problem))
            })
            .children(self.render_tags())
            .children(self.render_queue(cx));
        if !self.model.can_write() {
            return column;
        }
        // A message that is edited goes before what the Agent asks, which it takes along.
        let form = match self.composer.edit {
            Some(_) => None,
            None => self.render_questions(window, cx),
        };
        let written = match form {
            Some(form) => form,
            None => {
                let composer = self.render_composer(window, cx);
                v_flex()
                    .w_full()
                    .min_w_0()
                    .child(composer)
                    .child(self.render_under(cx))
                    .into_any_element()
            }
        };
        column.child(written)
    }

    /// The messages that wait, front first, on top of the composer or in its place.
    fn render_queue(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let queue = self.model.queue();
        let sending: Vec<(MessageId, String)> = self
            .sending
            .iter()
            .filter(|sending| sending.queued)
            .map(|sending| (sending.id, plain_text(&sending.parts)))
            .collect();
        // One about to take another's place is there already.
        let replacing = self.model.replacing().map(|message| message.id);
        let messages: Vec<&QueuedMessage> = (queue.messages.iter())
            .filter(|message| Some(message.id) != replacing)
            .collect();
        if messages.is_empty() && sending.is_empty() {
            return None;
        }
        let paused = queue
            .paused
            .filter(|_| !queue.messages.is_empty())
            .map(|reason| self.render_paused(reason, cx));
        let messages: Vec<Div> = messages
            .into_iter()
            .map(|message| self.render_queued(message, cx))
            .collect();
        let theme = cx.theme();
        let sending = sending.into_iter().map(|(_, text)| {
            queue_row(cx)
                .opacity(0.6)
                .child(Icon::new(Glyph::CornerDownRight).size_3p5().flex_none())
                .child(one_line(text))
        });
        let rows = paused.into_iter().chain(messages).chain(sending);
        Some(
            v_flex()
                .id("chat-queue")
                .debug_selector(|| "chat-queue".into())
                // Where the frame it stands on is straight.
                .mx(FRAME_RADIUS)
                .max_h(rems(QUEUE_MAX_HEIGHT))
                .overflow_y_scroll()
                .border_1()
                .border_color(theme.border)
                .map(|this| {
                    if self.model.can_write() {
                        this.border_b_0().rounded_t(px(9.))
                    } else {
                        this.rounded(px(9.))
                    }
                })
                .bg(theme.muted.opacity(0.5))
                .text_size(rems(0.8125))
                .children(
                    rows.enumerate()
                        .map(|(ix, row)| row.when(ix > 0, |row| row.border_t_1())),
                )
                .into_any_element(),
        )
    }

    /// Why the queue does not go on, and Continue, unless the last Turn has its own or the
    /// problem above has the way on.
    fn render_paused(&self, reason: PauseReason, cx: &mut Context<Self>) -> Div {
        let text = match reason {
            PauseReason::Interrupted => t!("chat.queue.paused.interrupted"),
            PauseReason::TurnFailed => t!("chat.queue.paused.turn_failed"),
            PauseReason::ProcessLost => {
                t!(
                    "chat.queue.paused.process_lost",
                    agent = self.facts.agent.label()
                )
            }
            PauseReason::ServerRestarted => t!("chat.queue.paused.server_restarted"),
        };
        queue_row(cx)
            .debug_selector(|| "chat-queue-paused".into())
            .child(Icon::new(Glyph::Pause).size_3p5().flex_none())
            .child(one_line(text.into_owned()))
            .when(self.model.queue_goes_on(), |this| {
                this.child(
                    Button::new("chat-queue-continue")
                        .debug_selector(|| "chat-queue-continue".into())
                        .flex_none()
                        .outline()
                        .xsmall()
                        .label(t!("chat.continue"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ask(ChatRequest::ContinueChat(actor(this.pane)), cx);
                        })),
                )
            })
    }

    fn render_queued(&self, message: &QueuedMessage, cx: &mut Context<Self>) -> Div {
        let id = message.id;
        let sender = (!message.sender.is_user_in_app()).then(|| sender_name(&message.sender));
        let edited = message.replaces.is_some();
        let steers = self.model.steers() && !message.command && !edited;
        let act = |name: &str, icon: Glyph, label: SharedString| {
            Button::new(SharedString::from(format!("chat-{name}-{id}")))
                .debug_selector({
                    let name = format!("chat-{name}");
                    move || name.clone()
                })
                .flex_none()
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(label.clone())
                .accessibility_label(label)
        };
        let message_ref = ChatMessageRef {
            pane: self.pane,
            id,
        };
        let images = message
            .parts
            .iter()
            .any(|part| matches!(part, condr_core::chat::MessagePart::Image(_)));
        queue_row(cx)
            .debug_selector(|| "chat-queued".into())
            .child(
                Icon::new(match &sender {
                    Some((icon, _)) => *icon,
                    None if edited => Glyph::Pencil,
                    None => Glyph::CornerDownRight,
                })
                .size_3p5()
                .flex_none(),
            )
            .children(sender.map(|(_, name)| {
                div()
                    .flex_none()
                    .text_color(cx.theme().muted_foreground)
                    .child(name)
            }))
            .when(images, |this| {
                this.child(Icon::new(Glyph::Image).size_3p5().flex_none())
            })
            .child(one_line(plain_text(&message.parts)))
            .when(steers, |this| {
                this.child(
                    act("send-now", Glyph::ArrowUp, t!("chat.queue.send_now").into()).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.ask(ChatRequest::SteerChatMessage(message_ref), cx);
                        }),
                    ),
                )
            })
            .child(
                act("take-back", Glyph::Undo2, t!("chat.queue.take_back").into())
                    .on_click(cx.listener(move |this, _, _, cx| _ = this.take_back(id, cx))),
            )
    }
}

fn queue_row(cx: &App) -> Div {
    h_flex()
        .flex_none()
        .w_full()
        .min_w_0()
        .min_h(rems(2.))
        .px_2p5()
        .gap_2()
        .border_color(cx.theme().border)
}

fn one_line(text: String) -> Div {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    div().flex_1().min_w_0().truncate().child(line)
}
