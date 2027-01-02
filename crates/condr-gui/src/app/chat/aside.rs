//! The Agent's to-do list, its subagents at work and its background tasks (ADR 0115, ADR 0121):
//! a card at the right of a wide Pane, small tags over the composer in a narrower one.

use super::device::BY;
use super::entries::running_mark;
use super::folds::Fold;
use super::host::Host as _;
use super::steps::{todo_count, todo_list};
use super::view::ChatView;
use condr_core::chat::{ChatState, EntryId, RunningStep, TodoItem};
use condr_core::protocol::{ChatRequest, ChatStepRef};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::{Popover, PopoverState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

/// The narrowest Pane with the card, at the default text size.
const WIDE: Pixels = px(1040.);
/// In rems, since it holds text.
const CARD_WIDTH: f32 = 15.625;
/// From the card to the Pane's edge.
const INSET: Pixels = px(16.);

/// What the conversation leaves free at the right for the card.
pub(super) fn margin(window: &Window) -> Pixels {
    window.rem_size() * CARD_WIDTH + INSET + px(20.)
}

fn is_empty(state: &ChatState) -> bool {
    state.todo.is_empty() && state.subagents.is_empty() && state.background.is_empty()
}

impl ChatView {
    /// Whether the card is there: the Pane is wide and there is something to put in it.
    pub(super) fn has_aside(&self) -> bool {
        self.width >= WIDE * self.scale() && !is_empty(self.model.state())
    }

    pub(super) fn render_aside(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.has_aside() {
            return None;
        }
        let state = self.model.state();
        let theme = cx.theme();
        let part = |title: SharedString, count: String, list: AnyElement| {
            let head = h_flex()
                .justify_between()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(div().font_medium().child(title))
                .child(count);
            v_flex().gap_1p5().child(head).child(list)
        };
        let steps = |title: SharedString, steps: &[RunningStep]| {
            let list = self.running(steps, cx);
            (!steps.is_empty()).then(|| part(title, steps.len().to_string(), list.render(None, cx)))
        };
        Some(
            v_flex()
                .debug_selector(|| "chat-aside".into())
                .occlude()
                .absolute()
                .top(px(14.))
                .right(INSET)
                .w(rems(CARD_WIDTH))
                .max_h(relative(0.6))
                .border_1()
                .border_color(theme.border)
                .rounded(theme.radius_lg)
                .bg(theme.background)
                .child(
                    v_flex()
                        .id("chat-aside-lists")
                        .w_full()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p_3()
                        .gap_3()
                        .when(!state.todo.is_empty(), |this| {
                            this.child(part(
                                t!("chat.aside.todo").into(),
                                todo_count(&state.todo),
                                todo_list(&state.todo, cx),
                            ))
                        })
                        .children(steps(t!("chat.aside.subagents").into(), &state.subagents))
                        .children(steps(t!("chat.aside.background").into(), &state.background)),
                )
                .into_any_element(),
        )
    }

    /// The same as tags, each opening on its list.
    pub(super) fn render_tags(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let state = self.model.state();
        if self.has_aside() || is_empty(state) {
            return None;
        }
        let tag = |id: &'static str, icon: Glyph, text: SharedString| {
            Button::new(id)
                .debug_selector(move || id.into())
                .outline()
                .xsmall()
                .rounded(px(999.))
                .icon(icon)
                .label(text)
        };
        let todo = (!state.todo.is_empty()).then(|| {
            let items: Vec<TodoItem> = state.todo.clone();
            Popover::new("chat-todo-tag-list")
                .anchor(Anchor::BottomLeft)
                .trigger(tag(
                    "chat-todo-tag",
                    Glyph::ListTodo,
                    todo_count(&items).into(),
                ))
                .content(move |_, _, cx| tag_list(todo_list(&items, cx)))
        });
        let steps = |id: &'static str, icon: Glyph, text: SharedString, steps: &[RunningStep]| {
            let list = self.running(steps, cx);
            (!steps.is_empty()).then(|| {
                Popover::new(SharedString::from(format!("{id}-list")))
                    .anchor(Anchor::BottomLeft)
                    .trigger(tag(id, icon, text))
                    .content(move |_, _, cx| tag_list(list.render(Some(cx.entity()), cx)))
            })
        };
        let subagents = match state.subagents.len() {
            1 => t!("chat.aside.subagent_count.one", count = 1),
            count => t!("chat.aside.subagent_count.other", count = count),
        };
        let background = match state.background.len() {
            1 => t!("chat.aside.background_count.one", count = 1),
            count => t!("chat.aside.background_count.other", count = count),
        };
        Some(
            h_flex()
                .pb_1p5()
                .gap_1p5()
                .flex_wrap()
                .children(todo)
                .children(steps(
                    "chat-subagents-tag",
                    Glyph::Bot,
                    subagents.into(),
                    &state.subagents,
                ))
                .children(steps(
                    "chat-background-tag",
                    Glyph::SquareTerminal,
                    background.into(),
                    &state.background,
                ))
                .into_any_element(),
        )
    }

    fn running(&self, steps: &[RunningStep], cx: &Context<Self>) -> Running {
        Running {
            steps: steps.to_vec(),
            stops: self.model.offer().abilities.stop_steps && self.model.can_write(),
            view: cx.weak_entity(),
        }
    }

    /// Goes to a step and opens it, once the page it is on is here.
    pub(in crate::app) fn reveal(&mut self, id: &EntryId, cx: &mut Context<Self>) {
        let Some(entry) = self.model.entry(id) else {
            if self.model.has_earlier() {
                self.sought = Some(id.clone());
                self.earlier_failed = None;
                self.load_earlier(cx);
            }
            return;
        };
        let mut parent = entry.parent.clone();
        while let Some(id) = parent {
            let above = self.model.entry(&id);
            parent = above.and_then(|entry| entry.parent.clone());
            self.folds.set(Fold::Step(id), true);
        }
        self.sync_rows();
        let holds = |row: &super::rows::Row| row.entries().contains(id);
        let Some(ix) = self.rows.iter().position(holds) else {
            return;
        };
        let row = self.rows[ix].entries()[0].clone();
        self.folds.set(Fold::Step(row), true);
        self.folds.set(Fold::Part(id.clone()), true);
        self.list.pause_following_tail();
        self.sync_rows();
        self.list.remeasure_items(ix..ix + 1);
        self.list.scroll_to(ListOffset {
            item_ix: ix,
            offset_in_item: px(0.),
        });
        cx.notify();
    }

    fn stop_step(&mut self, entry: EntryId, cx: &mut Context<Self>) {
        let (pane, by) = (self.pane, BY);
        self.ask(
            ChatRequest::StopChatStep(ChatStepRef { pane, entry, by }),
            cx,
        );
    }
}

fn tag_list(list: AnyElement) -> impl IntoElement {
    div()
        .w(rems(CARD_WIDTH))
        .max_h(rems(20.))
        .child(list)
        .overflow_y_scrollbar()
}

/// The subagents or the background tasks at work: a row leads to its step, and its button
/// stops that one.
struct Running {
    steps: Vec<RunningStep>,
    stops: bool,
    view: WeakEntity<ChatView>,
}

impl Running {
    /// `popover` is what it is in, which closes as a row is clicked.
    fn render(&self, popover: Option<Entity<PopoverState>>, cx: &App) -> AnyElement {
        let hover = cx.theme().muted;
        let rows = self.steps.iter().map(|step| {
            let (view, popover, entry) = (self.view.clone(), popover.clone(), step.entry.clone());
            h_flex()
                .id(SharedString::from(format!("chat-running-{entry}")))
                .debug_selector(|| "chat-running".into())
                .role(Role::Button)
                .aria_label(step.title.clone())
                .min_w_0()
                // The mark stays in line with the head above it.
                .mx(rems(-0.375))
                .px(rems(0.375))
                .min_h(rems(1.625))
                .gap_2()
                .rounded(cx.theme().radius)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .child(running_mark(cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(step.title.clone()),
                )
                .when(self.stops, |this| this.child(self.stop_button(step, cx)))
                .on_click(move |_, window, cx| {
                    if let Some(popover) = &popover {
                        popover.update(cx, |popover, cx| popover.dismiss(window, cx));
                    }
                    _ = view.update(cx, |view, cx| view.reveal(&entry, cx));
                })
        });
        v_flex()
            .w_full()
            .text_size(rems(0.8125))
            .children(rows)
            .into_any_element()
    }

    fn stop_button(&self, step: &RunningStep, cx: &App) -> Button {
        let (view, entry) = (self.view.clone(), step.entry.clone());
        let theme = cx.theme();
        let color = if step.stopping {
            theme.muted_foreground.opacity(0.4)
        } else {
            theme.foreground
        };
        Button::new(SharedString::from(format!("chat-stop-{entry}")))
            .debug_selector(|| "chat-stop-step".into())
            .ghost()
            .xsmall()
            .child(div().size(rems(0.5)).rounded(px(2.)).bg(color))
            .tooltip(t!("chat.aside.stop"))
            .accessibility_label(t!("chat.aside.stop"))
            .disabled(step.stopping)
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                _ = view.update(cx, |view, cx| view.stop_step(entry.clone(), cx));
            })
    }
}
