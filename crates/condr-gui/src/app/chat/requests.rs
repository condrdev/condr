//! What the Agent waits for, at the end of the conversation (ADR 0115): a permission request
//! or a plan as a card with its whole command, diff or text and the vendor's options in the
//! vendor's order; afterwards a line that says how it was answered. A question is only a line
//! here, since its form takes the composer's place.

use super::device::BY;
use super::entries::{chevron, cut_note, sender_name};
use super::folds::Fold;
use super::reveal::Reveal;
use super::steps::{diff_box, output_box};
use super::texts::{TextKey, markdown_view};
use super::view::ChatView;
use crate::widgets::problem_box::{Tone, problem_box};
use crate::widgets::spinner::spinner;
use condr_core::chat::{
    AllowRule, Entry, EntryId, OptionMeaning, RequestAnswer, RequestContent, RequestKind,
    RequestOption, RequestOutcome, RequestState, RuleReach, Sender, ToolCategory,
};
use condr_core::protocol::{ChatAnswer, ChatRequest};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::borrow::Cow;

impl ChatView {
    /// Answers the Request `id`; what is written in the composer goes with nothing here.
    pub(super) fn answer(&mut self, id: EntryId, answer: RequestAnswer, cx: &mut Context<Self>) {
        let request = ChatRequest::AnswerChatRequest(ChatAnswer {
            pane: self.pane,
            request: id.clone(),
            answer,
            by: BY,
        });
        if self.ask(request, cx) {
            self.answering.insert(id);
            cx.notify();
        }
    }

    pub(super) fn render_request(
        &mut self,
        id: &EntryId,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(entry) = self.model.entry(id).cloned() else {
            return div().into_any_element();
        };
        let Some(request) = entry.request() else {
            return div().into_any_element();
        };
        let summary = || entry.summary.clone();
        match &request.state {
            RequestState::Unsupported => self.render_unsupported(id, false, summary(), cx),
            RequestState::Waiting => match &request.kind {
                RequestKind::Unknown => self.render_unsupported(id, true, summary(), cx),
                RequestKind::Question { questions, .. } => self.render_asks(questions.len(), cx),
                RequestKind::Permission { .. } | RequestKind::PlanReview { .. } => {
                    self.render_card(id, request.clone(), window, cx)
                }
            },
            RequestState::Answered { .. } | RequestState::Withdrawn => {
                self.render_answered(&entry, request, open, window, cx)
            }
        }
    }

    /// One nobody here can answer: what it wanted, and where a Condr that can is had.
    fn render_unsupported(
        &self,
        id: &EntryId,
        waits: bool,
        summary: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let agent = self.facts.agent.label();
        let title = if waits {
            t!("chat.request.newer", agent = agent)
        } else {
            t!("chat.request.unsupported", agent = agent)
        };
        problem_box(id.as_str(), title, Some(summary), Tone::Warning, cx)
            .debug_selector(|| "chat-unsupported".into())
            .child(
                Button::new(SharedString::from(format!("chat-check-updates-{id}")))
                    .flex_none()
                    .outline()
                    .small()
                    .label(t!("chat.request.check_updates"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        let _ = this
                            .owner
                            .update(cx, |app, cx| app.show_updates(window, cx));
                    })),
            )
            .into_any_element()
    }

    /// The line for a question whose form is in the composer's place.
    fn render_asks(&self, questions: usize, cx: &App) -> AnyElement {
        h_flex()
            .debug_selector(|| "chat-asks".into())
            .gap_2()
            .text_size(rems(0.8125))
            .text_color(cx.theme().muted_foreground)
            .child(
                Icon::new(Glyph::CircleAlert)
                    .size_3p5()
                    .flex_none()
                    .text_color(cx.theme().danger),
            )
            .child(if questions == 1 {
                t!("chat.request.asks.one", count = 1)
            } else {
                t!("chat.request.asks.other", count = questions)
            })
            .into_any_element()
    }

    fn render_card(
        &mut self,
        id: &EntryId,
        cut: RequestContent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (request, whole) = match self.request(id) {
            Some(Ok(whole)) => (whole.clone(), Ok(true)),
            Some(Err(reason)) => (cut, Err(reason)),
            None => (cut, Ok(false)),
        };
        if whole == Ok(false) {
            let (key, pane, request) = (self.key, self.pane, id.clone());
            let _ = self
                .owner
                .update(cx, |app, _| app.fetch_chat_request(key, pane, request));
        }
        let (icon, title) = card_title(&request.kind);
        let body = self.request_body(id, &request.kind, window, cx);
        let plan = matches!(request.kind, RequestKind::PlanReview { .. });
        let busy = self.answering.contains(id);
        // What cannot be read whole can only be denied.
        let unread = whole != Ok(true);
        let mut primary = true;
        let mut main = Vec::new();
        let mut apart = Vec::new();
        for option in &request.options {
            let Some(label) = option_label(option, plan) else {
                continue;
            };
            let choose = {
                let (id, option) = (id.clone(), option.id.clone());
                cx.listener(move |this, _, _, cx| {
                    this.answer(
                        id.clone(),
                        RequestAnswer::Option {
                            id: option.clone(),
                            reason: None,
                        },
                        cx,
                    );
                })
            };
            // Several Requests may wait, each with an Allow.
            let name = SharedString::from(format!("chat-option-{id}-{}", option.id));
            let button = Button::new(name.clone())
                .debug_selector(move || name.to_string())
                .label(label)
                // Its rule can be a whole command.
                .max_w_full()
                .disabled(busy || (unread && !option.meaning.denies()))
                .on_click(choose);
            if for_good(option) {
                apart.push(always_row(button.outline(), option.rule.as_ref(), cx));
            } else if option.meaning == OptionMeaning::AllowOnce && std::mem::take(&mut primary) {
                main.push(button.primary());
            } else {
                main.push(button.outline());
            }
        }
        let theme = cx.theme();
        v_flex()
            .debug_selector(|| "chat-request".into())
            .w_full()
            .min_w_0()
            .gap_2p5()
            .px(rems(0.875))
            .py_3()
            .border_1()
            .border_color(theme.primary)
            .rounded(px(10.))
            .child(
                h_flex()
                    .gap_2()
                    .font_semibold()
                    .child(Icon::new(icon).size_4().flex_none())
                    .child(title),
            )
            .children(body)
            .map(|this| match whole {
                Ok(true) => this,
                Ok(false) => this.child(
                    h_flex()
                        .debug_selector(|| "chat-request-loading".into())
                        .gap_2()
                        .text_size(rems(0.8125))
                        .text_color(theme.muted_foreground)
                        .child(spinner(theme.muted_foreground).size_3p5())
                        .child(t!("chat.request.loading")),
                ),
                Err(reason) => {
                    let id = id.clone();
                    this.child(
                        problem_box(
                            id.as_str(),
                            t!("chat.request.not_whole"),
                            Some(reason.to_string()),
                            Tone::Danger,
                            cx,
                        )
                        .child(
                            Button::new(SharedString::from(format!("chat-request-again-{id}")))
                                .flex_none()
                                .outline()
                                .small()
                                .label(t!("chat.retry"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.whole.remove(&id);
                                    cx.notify();
                                })),
                        ),
                    )
                }
            })
            .child(h_flex().flex_wrap().gap_2().children(main))
            .when(!apart.is_empty(), |this| {
                this.child(
                    v_flex()
                        .debug_selector(|| "chat-always".into())
                        .pt_2p5()
                        .gap_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .children(apart),
                )
            })
            .into_any_element()
    }

    /// What a Request asks about: a diff, the whole command, the plan, the questions.
    fn request_body(
        &mut self,
        id: &EntryId,
        kind: &RequestKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut body = Vec::new();
        match kind {
            RequestKind::Permission {
                category,
                title,
                reason,
                input,
                diffs,
                ..
            } => {
                let (title, input) = (title.trim(), input.trim());
                let what = if input.is_empty() { title } else { input };
                for (part, diff) in diffs.iter().enumerate() {
                    let key = TextKey {
                        entry: id.clone(),
                        part,
                    };
                    let (texts, places) = (&mut self.texts, &self.facts.places);
                    body.push(diff_box(texts, places, key, diff, window, cx));
                }
                if diffs.is_empty() && !what.is_empty() {
                    body.push(output_box(
                        format!("chat-asked-{id}"),
                        what,
                        false,
                        window,
                        cx,
                    ));
                }
                let muted = cx.theme().muted_foreground;
                let line = |text: &str| {
                    div()
                        .text_size(rems(0.8125))
                        .text_color(muted)
                        .child(text.to_owned())
                        .into_any_element()
                };
                // A command's own description; an edit's path is over its diff.
                if *category != ToolCategory::Edit && title != what && !title.is_empty() {
                    body.push(line(title));
                }
                if let Some(reason) = reason.as_deref().filter(|reason| *reason != title) {
                    body.push(line(reason));
                }
            }
            RequestKind::PlanReview { plan } => {
                // The whole of one that came cut is another text, not a longer one.
                let key = TextKey {
                    entry: id.clone(),
                    part: plan.len(),
                };
                let state = self.texts.markdown(key, plan, cx);
                body.push(
                    markdown_view(&state, &self.facts.places, self.facts.code_font_size, cx)
                        .into_any_element(),
                );
            }
            RequestKind::Question { questions, .. } => {
                body.extend(questions.iter().map(|question| {
                    div()
                        .text_size(rems(0.8125))
                        .child(question.text.clone())
                        .into_any_element()
                }));
            }
            RequestKind::Unknown => {}
        }
        body
    }

    /// How a Request ended, which opens on what it asked.
    fn render_answered(
        &mut self,
        entry: &Entry,
        request: &RequestContent,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (icon, line, said) = match &request.state {
            RequestState::Answered { outcome, by, text } => {
                let by = by
                    .as_ref()
                    .filter(|by| !by.is_user_in_app())
                    .map(|by: &Sender| sender_name(by).1);
                let icon = if *outcome == RequestOutcome::Denied {
                    Glyph::X
                } else {
                    Glyph::Check
                };
                (
                    icon,
                    answered_text(&request.kind, *outcome, by),
                    text.clone(),
                )
            }
            _ => (Glyph::Undo2, t!("chat.answered.withdrawn"), String::new()),
        };
        let id = &entry.id;
        let fold = Fold::Step(id.clone());
        let shown = self.folds.shown(&fold, open);
        let mut body = Vec::new();
        if shown > 0. {
            body = self.request_body(id, &request.kind, window, cx);
            body.extend(entry.cut.map(|cut| cut_note(cut, cx)));
        }
        let theme = cx.theme();
        let hover = theme.foreground;
        let row = h_flex()
            .id(SharedString::from(format!("chat-answered-{id}")))
            .debug_selector(|| "chat-answered".into())
            .role(Role::Button)
            .aria_expanded(open)
            .w_full()
            .min_w_0()
            .gap_2()
            .text_size(rems(0.8125))
            .text_color(theme.muted_foreground)
            .cursor_pointer()
            .hover(move |style| style.text_color(hover))
            .child(Icon::new(icon).size_3p5().flex_none())
            .child(div().flex_none().child(line))
            .child(div().min_w_0().truncate().child(if said.trim().is_empty() {
                entry.summary.clone()
            } else {
                said
            }))
            .child(chevron(open))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(fold.clone(), !open, cx)));
        v_flex()
            .w_full()
            .min_w_0()
            .child(row)
            .when(!body.is_empty(), |this| {
                let id = SharedString::from(format!("chat-answered-body-{id}"));
                let body = v_flex()
                    .w_full()
                    .min_w_0()
                    .pt_1p5()
                    .pl(rems(super::entries::INDENT))
                    .gap_1p5()
                    .children(body);
                this.child(Reveal::new(id, shown, body))
            })
            .into_any_element()
    }
}

/// Whether an option decides about more than this one.
fn for_good(option: &RequestOption) -> bool {
    option.rule.is_some()
        || matches!(
            option.meaning,
            OptionMeaning::AllowAlways | OptionMeaning::DenyAlways
        )
}

fn card_title(kind: &RequestKind) -> (Glyph, Cow<'static, str>) {
    match kind {
        RequestKind::Permission { category, tool, .. } => match category {
            ToolCategory::Read => (Glyph::FileText, t!("chat.request.read")),
            ToolCategory::Edit => (Glyph::Pencil, t!("chat.request.edit")),
            ToolCategory::Run => (Glyph::Terminal, t!("chat.request.run")),
            ToolCategory::Search => (Glyph::Search, t!("chat.request.search")),
            ToolCategory::Fetch => (Glyph::Globe, t!("chat.request.fetch")),
            ToolCategory::Subagent => (Glyph::Bot, t!("chat.request.subagent")),
            ToolCategory::Other => (Glyph::Wrench, t!("chat.request.tool", tool = tool)),
        },
        _ => (Glyph::ListTodo, t!("chat.request.plan")),
    }
}

/// An option in the vendor's words, else in Condr's by what it means; `None` for one that
/// says neither.
fn option_label(option: &RequestOption, plan: bool) -> Option<SharedString> {
    if let Some(label) = option.label.clone().filter(|label| !label.is_empty()) {
        return Some(label.into());
    }
    let label = match option.meaning {
        OptionMeaning::AllowOnce if plan => t!("chat.request.approve"),
        OptionMeaning::AllowOnce => t!("chat.request.allow"),
        OptionMeaning::AllowAlways => t!("chat.request.always_allow"),
        OptionMeaning::AllowWithEdits => t!("chat.request.approve_with_edits"),
        OptionMeaning::DenyOnce if plan => t!("chat.request.keep_planning"),
        OptionMeaning::DenyOnce => t!("chat.request.deny"),
        OptionMeaning::DenyAlways => t!("chat.request.always_deny"),
        OptionMeaning::Other => return None,
    };
    Some(label.into_owned().into())
}

/// "Always allow" beside the rule it writes, where that is kept and whether a terminal
/// follows it too.
fn always_row(button: Button, rule: Option<&AllowRule>, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_x_2p5()
        .gap_y_1()
        .child(button)
        .when_some(rule, |this, rule| {
            let kept = match (rule.reach, rule.in_terminal) {
                (RuleReach::Conversation, true) => t!("chat.rule.conversation.in_terminal"),
                (RuleReach::Conversation, false) => t!("chat.rule.conversation.not_in_terminal"),
                (RuleReach::Folder, true) => t!("chat.rule.folder.in_terminal"),
                (RuleReach::Folder, false) => t!("chat.rule.folder.not_in_terminal"),
                (RuleReach::SharedFolder, true) => t!("chat.rule.shared_folder.in_terminal"),
                (RuleReach::SharedFolder, false) => t!("chat.rule.shared_folder.not_in_terminal"),
                (RuleReach::Everywhere, true) => t!("chat.rule.everywhere.in_terminal"),
                (RuleReach::Everywhere, false) => t!("chat.rule.everywhere.not_in_terminal"),
            };
            this.child(
                v_flex()
                    .min_w_0()
                    .text_xs()
                    .child(
                        div()
                            .font_family(theme.mono_font_family.clone())
                            .child(rule.text.clone()),
                    )
                    .child(div().text_color(theme.muted_foreground).child(kept)),
            )
        })
}

/// How a Request was answered, naming who did when that was not the user in an app.
fn answered_text(
    kind: &RequestKind,
    outcome: RequestOutcome,
    by: Option<SharedString>,
) -> Cow<'static, str> {
    let plan = matches!(kind, RequestKind::PlanReview { .. });
    let question = matches!(kind, RequestKind::Question { .. });
    match (outcome, by) {
        (RequestOutcome::Allowed | RequestOutcome::AlwaysAllowed, None) if plan => {
            t!("chat.answered.approved")
        }
        (RequestOutcome::Allowed | RequestOutcome::AlwaysAllowed, Some(name)) if plan => {
            t!("chat.answered.approved_by", name = name)
        }
        (RequestOutcome::Allowed, None) => t!("chat.answered.allowed"),
        (RequestOutcome::Allowed, Some(name)) => t!("chat.answered.allowed_by", name = name),
        (RequestOutcome::AlwaysAllowed, None) => t!("chat.answered.always"),
        (RequestOutcome::AlwaysAllowed, Some(name)) => t!("chat.answered.always_by", name = name),
        (RequestOutcome::Denied, None) if question => t!("chat.answered.skipped"),
        (RequestOutcome::Denied, Some(name)) if question => {
            t!("chat.answered.skipped_by", name = name)
        }
        (RequestOutcome::Denied, None) if !plan => t!("chat.answered.denied"),
        (RequestOutcome::Denied, Some(name)) if !plan => t!("chat.answered.denied_by", name = name),
        // Comments send a plan back whatever they are called.
        (_, None) if plan => t!("chat.answered.commented"),
        (_, Some(name)) if plan => t!("chat.answered.commented_by", name = name),
        (_, None) => t!("chat.answered.answered"),
        (_, Some(name)) => t!("chat.answered.answered_by", name = name),
    }
}
