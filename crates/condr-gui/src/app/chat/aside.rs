//! The Agent's to-do list and its subagents at work (ADR 0115): a card at the right of a wide
//! Pane, small tags over the composer in a narrower one.

use super::entries::running_mark;
use super::steps::{todo_count, todo_list};
use super::view::ChatView;
use condr_core::chat::{RunningSubagent, TodoItem};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::button::Button;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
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

impl ChatView {
    /// Whether the card is there: the Pane is wide and there is something to put in it.
    pub(super) fn has_aside(&self) -> bool {
        let state = self.model.state();
        self.width >= WIDE * self.scale() && !(state.todo.is_empty() && state.subagents.is_empty())
    }

    pub(super) fn render_aside(&self, cx: &App) -> Option<AnyElement> {
        if !self.has_aside() {
            return None;
        }
        let state = self.model.state();
        let theme = cx.theme();
        let head = |title: SharedString, count: Option<String>| {
            h_flex()
                .justify_between()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(div().font_medium().child(title))
                .children(count)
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
                            this.child(
                                v_flex()
                                    .gap_1p5()
                                    .child(head(
                                        t!("chat.aside.todo").into(),
                                        Some(todo_count(&state.todo)),
                                    ))
                                    .child(todo_list(&state.todo, cx)),
                            )
                        })
                        .when(!state.subagents.is_empty(), |this| {
                            this.child(
                                v_flex()
                                    .gap_1p5()
                                    .child(head(t!("chat.aside.subagents").into(), None))
                                    .child(subagent_list(&state.subagents, cx)),
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    /// The same as tags, each opening on its list.
    pub(super) fn render_tags(&self) -> Option<AnyElement> {
        let state = self.model.state();
        if self.has_aside() || (state.todo.is_empty() && state.subagents.is_empty()) {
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
        let subagents = (!state.subagents.is_empty()).then(|| {
            let subagents = state.subagents.clone();
            let count = subagents.len();
            let text = if count == 1 {
                t!("chat.aside.subagent_count.one", count = 1)
            } else {
                t!("chat.aside.subagent_count.other", count = count)
            };
            Popover::new("chat-subagents-tag-list")
                .anchor(Anchor::BottomLeft)
                .trigger(tag("chat-subagents-tag", Glyph::Bot, text.into()))
                .content(move |_, _, cx| tag_list(subagent_list(&subagents, cx)))
        });
        Some(
            h_flex()
                .pb_1p5()
                .gap_1p5()
                .children(todo)
                .children(subagents)
                .into_any_element(),
        )
    }
}

fn tag_list(list: AnyElement) -> impl IntoElement {
    div()
        .w(rems(CARD_WIDTH))
        .max_h(rems(20.))
        .child(list)
        .overflow_y_scrollbar()
}

fn subagent_list(subagents: &[RunningSubagent], cx: &App) -> AnyElement {
    v_flex()
        .w_full()
        .gap_1()
        .text_size(rems(0.8125))
        .children(subagents.iter().map(|subagent| {
            h_flex()
                .min_w_0()
                .gap_2()
                .child(running_mark(cx))
                .child(div().min_w_0().truncate().child(subagent.title.clone()))
        }))
        .into_any_element()
}
