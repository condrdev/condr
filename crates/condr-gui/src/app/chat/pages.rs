//! A Chat with no conversation to show (ADR 0115): the empty one, whose Agent can still be
//! chosen, the question of trust before anything starts in a folder, and an Agent that is not
//! there, not signed in or too old, which fill the Pane; and the problems that stand at the
//! composer.

use super::device::actor;
use super::view::{COLUMN, ChatView};
use crate::app::new_chat::OpensAs;
use crate::widgets::icons::agent_mark;
use crate::widgets::problem_box::{Tone, problem_box};
use condr_core::chat::{ChatPhase, ChatProblem, ChatProblemKind, MessagePart};
use condr_core::protocol::ChatRequest;
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

impl ChatView {
    fn problem(&self) -> Option<&ChatProblem> {
        match &self.model.state().phase {
            ChatPhase::Problem(problem) => Some(problem),
            _ => None,
        }
    }

    /// The problem that fills the Pane, if there is one.
    pub(super) fn page(&self) -> Option<&ChatProblem> {
        self.problem().filter(|problem| {
            matches!(
                problem.kind,
                ChatProblemKind::FolderNotTrusted
                    | ChatProblemKind::NotInstalled
                    | ChatProblemKind::NotSignedIn
                    | ChatProblemKind::TooOld
            )
        })
    }

    pub(super) fn render_page(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let problem = self.page()?.clone();
        let agent = self.facts.agent.label();
        let (title, mut detail) = match problem.kind {
            ChatProblemKind::FolderNotTrusted => {
                (t!("chat.trust.title"), Some(self.facts.directory.clone()))
            }
            ChatProblemKind::NotInstalled => {
                (t!("chat.problem.not_installed", agent = agent), None)
            }
            ChatProblemKind::NotSignedIn => (t!("chat.problem.not_signed_in", agent = agent), None),
            _ => match (&problem.needed, &problem.found) {
                (Some(needed), found) => (
                    t!("chat.problem.too_old", agent = agent, version = needed),
                    found
                        .as_ref()
                        .map(|found| t!("chat.problem.found", version = found).into_owned()),
                ),
                (None, _) => (t!("chat.problem.too_old_unknown", agent = agent), None),
            },
        };
        let trust = problem.kind == ChatProblemKind::FolderNotTrusted;
        if detail.is_none() && !problem.message.is_empty() {
            detail = Some(problem.message.clone());
        }
        let theme = cx.theme();
        let retry = Button::new("chat-problem-retry")
            .debug_selector(|| "chat-problem-retry".into())
            .primary()
            .label(t!("chat.retry"))
            .on_click(cx.listener(|this, _, _, cx| this.retry(cx)));
        let buttons = h_flex().flex_wrap().justify_center().gap_2();
        let buttons = if trust {
            buttons
                .child(
                    Button::new("chat-trust-no")
                        .debug_selector(|| "chat-trust-no".into())
                        .outline()
                        .label(t!("chat.trust.refuse"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            let (key, pane) = (this.key, this.pane);
                            let _ = this
                                .owner
                                .update(cx, |app, cx| app.close_pane_on(key, pane, window, cx));
                        })),
                )
                .child(
                    Button::new("chat-trust-yes")
                        .debug_selector(|| "chat-trust-yes".into())
                        .primary()
                        .label(t!("chat.trust.accept"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ask(ChatRequest::TrustChatFolder(actor(this.pane)), cx);
                        })),
                )
        } else {
            buttons
                .child(
                    Button::new("chat-open-terminal")
                        .debug_selector(|| "chat-open-terminal".into())
                        .outline()
                        .icon(Glyph::SquareTerminal)
                        .label(t!("chat.problem.open_terminal"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let (key, pane) = (this.key, this.pane);
                            let _ = this
                                .owner
                                .update(cx, |app, _| app.open_terminal_beside(key, pane));
                        })),
                )
                .child(retry)
        };
        Some(
            v_flex()
                .id("chat-page")
                .debug_selector(|| "chat-page".into())
                .size_full()
                .overflow_y_scroll()
                .items_center()
                .justify_center()
                .p_6()
                .gap_3()
                .text_center()
                .child(
                    agent_mark(self.facts.agent, theme.foreground)
                        .size(px(28.))
                        .flex_none(),
                )
                .child(div().text_size(rems(0.9375)).font_semibold().child(title))
                .children(detail.map(|detail| {
                    div()
                        .max_w_full()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(rems(0.8125))
                        .when(!trust, |this| this.text_color(theme.muted_foreground))
                        .child(detail)
                }))
                .when(trust, |this| {
                    this.child(
                        div()
                            .text_size(rems(0.8125))
                            .text_color(theme.muted_foreground)
                            .child(t!("chat.trust.hooks")),
                    )
                })
                .child(buttons)
                // Another Agent may know the folder, or be here.
                .when(self.model.state().empty, |this| {
                    this.child(self.render_agent_picker(cx))
                })
                .into_any_element(),
        )
    }

    /// Starts the Agent again, or lets the last Turn go on.
    fn retry(&mut self, cx: &mut Context<Self>) {
        self.ask(ChatRequest::ContinueChat(actor(self.pane)), cx);
    }

    /// What is wrong with the whole Chat, at the composer.
    pub(super) fn render_problem(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let button = |id: &'static str, label: SharedString| {
            Button::new(id)
                .debug_selector(move || id.into())
                .flex_none()
                .outline()
                .small()
                .label(label)
        };
        let retry = |cx: &mut Context<Self>| {
            button("chat-problem-retry", t!("chat.retry").into())
                .on_click(cx.listener(|this, _, _, cx| this.retry(cx)))
        };
        let agent = self.facts.agent.label();
        let (title, detail, tone, action) = if let Some(reason) = &self.watch_failed {
            let again = button("chat-watch-again", t!("chat.retry").into()).on_click(cx.listener(
                |this, _, _, cx| {
                    let (key, pane) = (this.key, this.pane);
                    this.watch_failed = None;
                    let _ = this
                        .owner
                        .update(cx, |app, _| app.watch_chat_again(key, pane));
                    cx.notify();
                },
            ));
            (
                t!("chat.problem.watch"),
                Some(reason.to_string()),
                Tone::Danger,
                again,
            )
        } else {
            let problem = self.problem()?;
            let detail = Some(problem.message.clone()).filter(|message| !message.is_empty());
            match problem.kind {
                ChatProblemKind::HeldElsewhere => match problem.pane {
                    Some(pane) => (
                        t!("chat.problem.held_by_pane"),
                        None,
                        Tone::Warning,
                        button("chat-go-to-pane", t!("chat.problem.go_to_pane").into()).on_click(
                            cx.listener(move |this, _, window, cx| {
                                let key = this.key;
                                let _ = this.owner.update(cx, |app, cx| {
                                    app.select_pane_as(key, pane, true, window, cx)
                                });
                            }),
                        ),
                    ),
                    None => (t!("chat.problem.held"), detail, Tone::Warning, retry(cx)),
                },
                ChatProblemKind::ConversationGone => (
                    t!("chat.problem.gone"),
                    detail,
                    Tone::Danger,
                    button("chat-start-anew", t!("chat.problem.start_anew").into()).on_click(
                        cx.listener(|this, _, _, cx| {
                            // What `/clear` does, which Condr carries out for every Agent.
                            this.send(vec![MessagePart::Text("/clear".into())], false, cx);
                        }),
                    ),
                ),
                ChatProblemKind::StartFailed | ChatProblemKind::SwitchFailed => (
                    t!("chat.problem.start_failed", agent = agent),
                    detail,
                    Tone::Danger,
                    retry(cx),
                ),
                // These fill the Pane.
                ChatProblemKind::FolderNotTrusted
                | ChatProblemKind::NotInstalled
                | ChatProblemKind::NotSignedIn
                | ChatProblemKind::TooOld => return None,
            }
        };
        let back = self
            .problem()
            .filter(|problem| {
                self.watch_failed.is_none() && problem.kind == ChatProblemKind::SwitchFailed
            })
            .map(|_| {
                button(
                    "chat-switch-back",
                    t!("agent_switch.back_to_terminal").into(),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    let (key, pane) = (this.key, this.pane);
                    let _ = this.owner.update(cx, |app, cx| {
                        app.switch_agent(key, pane, OpensAs::Terminal, cx);
                    });
                }))
            });
        Some(
            problem_box("chat", title, detail, tone, cx)
                .debug_selector(|| "chat-problem".into())
                .children(back)
                .child(action)
                .into_any_element(),
        )
    }

    /// A Chat no one has written to yet.
    pub(super) fn render_empty(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let writing = self.render_writing(window, cx);
        let theme = cx.theme();
        let folder = self.facts.places.folder(&self.facts.directory);
        let folder = folder.map(|folder| {
            h_flex()
                .debug_selector(|| "chat-folder".into())
                .min_w_0()
                .px_1()
                .pb_1p5()
                .gap_1p5()
                .text_size(rems(0.8125))
                .text_color(theme.muted_foreground)
                .child(Icon::new(Glyph::FolderTree).size_3p5().flex_none())
                .child(div().min_w_0().truncate().child(folder.to_owned()))
        });
        v_flex()
            .debug_selector(|| "chat-empty".into())
            .size_full()
            .items_center()
            .justify_center()
            .px(self.gutter())
            .gap(rems(1.125))
            .child(
                div()
                    .text_size(rems(1.125))
                    .font_semibold()
                    .text_center()
                    .child(t!("chat.empty.title", agent = self.facts.agent.label())),
            )
            .child(
                v_flex()
                    .w_full()
                    .max_w(rems(COLUMN))
                    .children(folder)
                    .child(writing),
            )
            .into_any_element()
    }
}
