//! An Agent's question, whose form takes the composer's place (ADR 0115): the Kit's
//! `Questionnaire` over the vendor's questions in the vendor's order, one at a time, with one
//! answer, several or one's own words, masked where the answer is a secret.

use super::texts::{TextKey, markdown_view};
use super::view::ChatView;
use condr_core::chat::{
    EntryId, Question, QuestionFormat, RequestAnswer, RequestContent, RequestKind,
};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::base::SelectableText;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::questionnaire::{
    Questionnaire, QuestionnaireActions, QuestionnaireChoice, QuestionnaireChoiceDefinition,
    QuestionnaireChoiceDescription, QuestionnaireChoices, QuestionnaireError, QuestionnaireEvent,
    QuestionnaireInput, QuestionnaireInputDefinition, QuestionnaireItem,
    QuestionnaireItemDefinition, QuestionnaireNext, QuestionnairePrevious,
    QuestionnaireShortcutMode, QuestionnaireSkip, QuestionnaireState, QuestionnaireSubmission,
    QuestionnaireSubmit, QuestionnaireValidationError,
};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::collections::BTreeMap;
use std::rc::Rc;

/// The most of the Pane a form takes before it scrolls.
const MAX_SHARE: f32 = 0.65;

/// The form of the Request it is for, with what is chosen and written in it.
pub(super) struct Questions {
    pub(super) request: EntryId,
    message: Option<SharedString>,
    questions: Rc<[Question]>,
    pub(super) state: Entity<QuestionnaireState>,
    _submitted: Subscription,
}

impl Questions {
    /// `None` for a Request with nothing to ask.
    fn new(
        request: EntryId,
        message: Option<String>,
        questions: &[Question],
        window: &mut Window,
        cx: &mut Context<ChatView>,
    ) -> Option<Self> {
        if questions.is_empty() {
            return None;
        }
        // Named by their place, which cannot repeat as a vendor's ids might.
        let items = questions
            .iter()
            .enumerate()
            .map(|(ix, question)| definition(ix, question, window, cx))
            .collect();
        let state = cx.new(|cx| {
            QuestionnaireState::new(items, cx)
                .expect("the questions and their options are named by their place")
                .with_shortcuts(QuestionnaireShortcutMode::Numbers)
        });
        let submitted = cx.subscribe_in(&state, window, |this, _, event, window, cx| match event {
            QuestionnaireEvent::Submit(submission) => this.submit_questions(submission, cx),
            // The Kit gives the keyboard to the question itself, where nothing can be typed.
            QuestionnaireEvent::CurrentItemChanged { .. } => {
                if let Some(form) = &this.questions {
                    form.focus_handle(cx).focus(window, cx);
                }
            }
            _ => {}
        });
        // The view is cached, so what the form shows is drawn again on its word.
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        Some(Self {
            request,
            message: message.map(SharedString::from),
            questions: questions.into(),
            state,
            _submitted: submitted,
        })
    }

    /// The question on show, or its input where one's own words are the only answer.
    pub(super) fn focus_handle(&self, cx: &App) -> FocusHandle {
        let state = self.state.read(cx);
        let Some(item) = state.current_item() else {
            return state.focus_handle().clone();
        };
        let only_words = state
            .item_definition(item)
            .is_some_and(|definition| definition.choices().is_empty());
        match state.input_state(item).filter(|_| only_words) {
            Some(input) => input.focus_handle(cx),
            None => state
                .item_focus_handle(item)
                .unwrap_or(state.focus_handle())
                .clone(),
        }
    }
}

/// Whether one's own words can be written: where they are the only answer there can be, too.
fn takes_words(question: &Question) -> bool {
    question.own_words || question.options.is_empty()
}

fn definition(
    ix: usize,
    question: &Question,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> QuestionnaireItemDefinition {
    let choices = question.options.iter().enumerate().map(|(ix, option)| {
        let choice = QuestionnaireChoiceDefinition::new(ix.to_string(), option.label.clone());
        match &option.description {
            Some(description) => choice.with_description(description.clone()),
            None => choice,
        }
    });
    let mut item = QuestionnaireItemDefinition::new(ix.to_string(), question.text.clone())
        .with_required(question.required)
        .with_multiple(question.multiple)
        .with_choices(choices);
    if takes_words(question) {
        let placeholder = if question.options.is_empty() {
            t!("chat.question.answer")
        } else {
            t!("chat.question.other")
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder.clone())
                .masked(question.secret)
        });
        item = item.with_input(QuestionnaireInputDefinition::new(input, placeholder));
    }
    let format = question.format;
    item.with_validator(move |context| {
        let words = context.answer().freeform().map(|words| words.trim());
        match (format, words) {
            (QuestionFormat::Integer, Some(words)) if words.parse::<i128>().is_err() => {
                Err(t!("chat.question.integer").into())
            }
            (QuestionFormat::Number, Some(words))
                if !words.parse::<f64>().is_ok_and(f64::is_finite) =>
            {
                Err(t!("chat.question.number").into())
            }
            _ => Ok(()),
        }
    })
}

/// Each question's id with what was chosen, by id, and then one's own words. One passed over
/// is left out.
fn answers(
    questions: &[Question],
    submission: &QuestionnaireSubmission,
) -> BTreeMap<String, Vec<String>> {
    questions
        .iter()
        .zip(submission.items())
        .filter_map(|(question, item)| {
            let answer = item.answer();
            let chosen = question
                .options
                .iter()
                .enumerate()
                .filter(|(ix, _)| {
                    let ix = ix.to_string();
                    answer.choices().iter().any(|choice| *choice == ix)
                })
                .map(|(_, option)| option.id.clone());
            let words = answer.freeform().map(|words| match question.format {
                QuestionFormat::Text => words.to_string(),
                QuestionFormat::Number | QuestionFormat::Integer => words.trim().to_owned(),
            });
            let given: Vec<String> = chosen.chain(words).collect();
            (!given.is_empty()).then(|| (question.id.clone(), given))
        })
        .collect()
}

impl ChatView {
    /// Has the form of the first question that waits, once it is here whole. Once that is
    /// another or none, says whether the keyboard was in the one before.
    pub(super) fn renew_questions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        let id = self.model.state().requests.iter().find(|id| {
            self.model
                .entry(id)
                .and_then(|entry| entry.request())
                .is_some_and(|request| matches!(request.kind, RequestKind::Question { .. }))
        });
        if self.questions.as_ref().map(|form| &form.request) == id {
            return None;
        }
        let id = id.cloned();
        let answered = self.questions.take().is_some_and(|form| {
            form.state
                .read(cx)
                .focus_handle()
                .contains_focused(window, cx)
        });
        if let Some(id) = id {
            match self.request(&id) {
                Some(Ok(RequestContent {
                    kind: RequestKind::Question { message, questions },
                    ..
                })) => {
                    let (message, questions) = (message.clone(), questions.clone());
                    self.questions = Questions::new(id, message, &questions, window, cx);
                }
                Some(_) => {}
                None => {
                    let (key, pane) = (self.key, self.pane);
                    let _ = self
                        .owner
                        .update(cx, |app, _| app.fetch_chat_request(key, pane, id));
                }
            }
        }
        Some(answered)
    }

    /// Hands the keyboard over as the form comes and goes.
    pub(super) fn sync_questions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.composer.input.focus_handle(cx);
        let writing = input.is_focused(window);
        let Some(answered) = self.renew_questions(window, cx) else {
            return;
        };
        let focus = match &self.questions {
            // Whoever is in the middle of a message must not answer with its next letter.
            Some(_) if writing && !self.composer.is_empty(cx) => self.focus_handle.clone(),
            Some(form) if writing || answered => form.focus_handle(cx),
            None if answered => input,
            _ => return,
        };
        window.defer(cx, move |window, cx| focus.focus(window, cx));
    }

    fn submit_questions(&mut self, submission: &QuestionnaireSubmission, cx: &mut Context<Self>) {
        let Some(form) = &self.questions else {
            return;
        };
        if self.answering.contains(&form.request) {
            return;
        }
        let answers = answers(&form.questions, submission);
        let answer = if answers.is_empty() {
            RequestAnswer::Deny { reason: None }
        } else {
            RequestAnswer::Answers(answers)
        };
        self.answer(form.request.clone(), answer, cx);
    }

    /// The form, in the composer's place.
    pub(super) fn render_questions(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let form = self.questions.as_ref()?;
        let (state, request) = (form.state.clone(), form.request.clone());
        let (questions, message) = (form.questions.clone(), form.message.clone());
        let busy = self.answering.contains(&request);
        let ix = state.read(cx).current_ix().unwrap_or_default();
        let question = questions.get(ix)?;
        let name = SharedString::from(ix.to_string());
        let previews: Vec<Option<AnyElement>> = question
            .options
            .iter()
            .enumerate()
            .map(|(option_ix, option)| {
                let preview = option.preview.as_ref()?;
                let before = questions[..ix]
                    .iter()
                    .map(|question| question.options.len());
                let key = TextKey {
                    entry: request.clone(),
                    part: before.sum::<usize>() + option_ix,
                };
                let state = self.texts.markdown(key, preview, cx);
                Some(markdown_view(&state, &self.facts.places, cx).into_any_element())
            })
            .collect();
        let choices =
            question
                .options
                .iter()
                .enumerate()
                .zip(previews)
                .map(|((ix, option), preview)| {
                    QuestionnaireChoice::new(&state, name.clone(), ix.to_string())
                        .content_style(StyleRefinement::default().min_w_0())
                        .when_some(preview, |this, preview| {
                            this.child(option.label.clone())
                                .when_some(option.description.clone(), |this, description| {
                                    this.child(
                                        QuestionnaireChoiceDescription::new()
                                            .small()
                                            .child(description),
                                    )
                                })
                                .child(preview)
                        })
                });
        let error = state.read(cx).error(&name).map(|error| match error {
            QuestionnaireValidationError::Message(message) => message.clone(),
            QuestionnaireValidationError::Required => t!("chat.question.required").into(),
            _ => t!("chat.question.unanswered").into(),
        });
        let theme = cx.theme();
        let total = questions.len();
        let title = question
            .header
            .clone()
            .filter(|header| !header.is_empty() && *header != question.text);
        let text = |key: &str, text: SharedString| {
            SelectableText::new(
                SharedString::from(format!("chat-{key}-{request}-{ix}")),
                text,
            )
        };
        let asked = text("question", question.text.clone().into());
        let head = h_flex()
            .items_start()
            .gap_2()
            .child(
                Icon::new(Glyph::MessageCircleQuestionMark)
                    .size_4()
                    .flex_none()
                    .mt(rems(0.1875)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_semibold()
                    .map(|this| match &title {
                        Some(title) => this.child(title.clone()),
                        None => this.child(asked),
                    }),
            )
            .when(total > 1, |this| {
                this.child(
                    div()
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .child(format!("{} / {total}", ix + 1)),
                )
            })
            .child({
                let request = request.clone();
                Button::new("chat-question-dismiss")
                    .debug_selector(|| "chat-question-dismiss".into())
                    .flex_none()
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .disabled(busy)
                    .tooltip(t!("chat.question.dismiss"))
                    .accessibility_label(t!("chat.question.dismiss"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.answer(request.clone(), RequestAnswer::Deny { reason: None }, cx);
                    }))
            });
        let form = Questionnaire::new(&state)
            .child(
                QuestionnaireItem::new(&state, name.clone())
                    .when(!question.options.is_empty(), |this| {
                        this.child(
                            QuestionnaireChoices::new(&state, name.clone()).children(choices),
                        )
                    })
                    .child(QuestionnaireInput::new(&state, name.clone()))
                    .children(
                        error.map(|error| QuestionnaireError::new(&state, name).child(error)),
                    ),
            )
            .child(
                QuestionnaireActions::new(&state)
                    .child(QuestionnairePrevious::new(&state).child(t!("chat.question.previous")))
                    .child(QuestionnaireSkip::new(&state).child(t!("chat.question.skip")))
                    .child(QuestionnaireNext::new(&state).child(t!("chat.question.next")))
                    .child(QuestionnaireSubmit::new(&state).child(t!("chat.question.submit"))),
            );
        Some(
            v_flex()
                .id("chat-questions")
                .debug_selector(|| "chat-questions".into())
                .w_full()
                .min_w_0()
                .max_h(window.viewport_size().height * MAX_SHARE)
                .overflow_y_scroll()
                .gap_2p5()
                .px(rems(0.875))
                .py_3()
                .border_1()
                .border_color(theme.primary)
                .rounded(px(10.))
                .when(busy, |this| this.opacity(0.6))
                .child(head)
                .children(
                    message
                        .filter(|_| ix == 0)
                        .map(|message| text("message", message)),
                )
                .when(title.is_some(), |this| {
                    this.child(text("question", question.text.clone().into()))
                })
                .child(form)
                .into_any_element(),
        )
    }
}
