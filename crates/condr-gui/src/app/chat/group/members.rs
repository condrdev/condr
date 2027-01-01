//! A group chat's Members (ADR 0120): what each is at, in a column beside the conversation or
//! a strip over it, whom a message can name, and the open one's own Chat.

use super::super::completion::Person;
use super::super::entries::{duration_text, now_ms};
use super::device::target;
use super::view::GroupView;
use crate::app::left_sidebar::working_dot;
use crate::app::new_chat::item_with_aside;
use crate::widgets::dialogs::{DangerConfirm, confirm_danger};
use crate::widgets::icons::agent_mark;
use condr_core::chat::ToolCategory;
use condr_core::group::{GroupActivity, GroupMemberState};
use condr_core::protocol::{GroupMemberAdd, GroupMemberRemove, GroupRequest};
use condr_core::{AgentState, PaneId};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::base::cached_unless_a11y;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::borrow::Cow;

/// How wide the Members' column is, in rems.
const COLUMN: f32 = 15.5;
/// How much of the Pane an open Member's Chat takes beside the conversation.
const PANEL: f32 = 0.46;

/// It is at work, or waits for the person with something of its work.
pub(super) fn is_busy(member: &GroupMemberState) -> bool {
    matches!(member.state, AgentState::Working | AgentState::Blocked)
}

/// What a Member is at, and whether the person has to see to it; `None` at rest.
pub(super) fn doing(member: &GroupMemberState) -> Option<(SharedString, bool)> {
    let with = |what: Cow<'static, str>| {
        let detail = member.detail.as_deref().filter(|detail| !detail.is_empty());
        let says = match detail {
            Some(detail) => format!("{what} · {detail}"),
            None => what.into_owned(),
        };
        (SharedString::from(says), true)
    };
    match member.state {
        AgentState::Blocked => Some(with(t!("group.state.blocked"))),
        AgentState::Error => Some(with(t!("group.state.failed"))),
        AgentState::Working => Some((activity(member.activity.as_ref()).into(), false)),
        _ => None,
    }
}

fn activity(activity: Option<&GroupActivity>) -> String {
    let Some(GroupActivity { category, title }) = activity else {
        return t!("group.state.thinking").into_owned();
    };
    let says = match category {
        None => t!("group.state.writing"),
        Some(_) if title.trim().is_empty() => t!("group.state.working"),
        Some(ToolCategory::Read) => t!("group.state.reading", what = title),
        Some(ToolCategory::Edit) => t!("group.state.editing", what = title),
        Some(ToolCategory::Run) => t!("group.state.running", what = title),
        Some(ToolCategory::Search) => t!("group.state.searching", what = title),
        Some(ToolCategory::Fetch) => t!("group.state.fetching", what = title),
        Some(ToolCategory::Subagent) => t!("group.state.delegating", what = title),
        Some(ToolCategory::Other) => return title.clone(),
    };
    says.into_owned()
}

/// How long it has been at it.
pub(super) fn worked(member: &GroupMemberState) -> Option<String> {
    let since = member.since.filter(|_| is_busy(member))?;
    Some(duration_text(now_ms().saturating_sub(since)))
}

/// The dot of what state it is in; none at rest.
pub(super) fn dot(member: &GroupMemberState, cx: &App) -> Option<AnyElement> {
    match member.state {
        AgentState::Working => Some(working_dot(cx.theme().warning).into_any_element()),
        AgentState::Blocked | AgentState::Error => Some(
            div()
                .size(px(6.))
                .flex_none()
                .rounded_full()
                .bg(cx.theme().danger)
                .into_any_element(),
        ),
        _ => None,
    }
}

/// Its Agent's mark on a tile `size` rems wide, with its dot in the corner.
fn portrait(member: &GroupMemberState, size: f32, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .relative()
        .flex_none()
        .size(rems(size))
        .justify_center()
        .rounded(theme.radius)
        .bg(theme.secondary)
        .child(agent_mark(member.agent, theme.foreground).size(rems(size * 0.57)))
        .children(dot(member, cx).map(|dot| {
            div()
                .absolute()
                .right(px(-2.))
                .bottom(px(-2.))
                .p(px(1.5))
                .rounded_full()
                .bg(theme.background)
                .child(dot)
        }))
}

impl GroupView {
    fn toggle_member(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        let open = (self.open != Some(pane)).then_some(pane);
        self.open_member(open, window, cx);
    }

    /// Whom `@` can name: every Member, and all of them at once.
    pub(super) fn people_named(&self, query: &str) -> Vec<Person> {
        let query = query.to_lowercase();
        let members = self.model.members().iter().map(|member| Person {
            name: member.name.clone(),
            agent: Some(member.agent),
            says: doing(member).map_or_else(
                || member.agent.label().to_owned(),
                |(says, _)| says.to_string(),
            ),
        });
        let everyone = Person {
            name: t!("group.everyone").into_owned(),
            agent: None,
            says: String::new(),
        };
        let people = members.chain([everyone]);
        people
            .filter(|person| person.name.to_lowercase().starts_with(&query))
            .collect()
    }

    /// The Roles more Members can have.
    fn render_add_member(&self, cx: &mut Context<Self>) -> AnyElement {
        let state = self.model.state();
        let roles = state.map_or(&[][..], |state| &state.roles).to_vec();
        let full = state.is_none_or(|state| state.members.len() >= state.max_members as usize);
        let tip = match state.filter(|_| full) {
            Some(state) => t!("group.add_member_full", count = state.max_members),
            None => t!("group.add_member"),
        };
        let view = cx.weak_entity();
        Button::new("group-add-member")
            .debug_selector(|| "group-add-member".into())
            .flex_none()
            .ghost()
            .xsmall()
            .icon(IconName::Plus)
            .text_color(cx.theme().muted_foreground)
            .disabled(full || roles.is_empty())
            .tooltip(tip)
            .accessibility_label(t!("group.add_member"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                let muted = cx.theme().muted_foreground;
                roles.iter().fold(menu, |menu, role| {
                    let (view, name) = (view.clone(), role.name.clone());
                    menu.item(
                        item_with_aside(role.name.clone(), role.agent.label())
                            .icon(agent_mark(role.agent, muted))
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    let target = target(this.pane);
                                    let role = name.clone();
                                    let add = GroupMemberAdd { target, role };
                                    this.ask_group(GroupRequest::AddGroupMember(add), cx);
                                });
                            }),
                    )
                })
            })
            .into_any_element()
    }

    /// The Members beside the conversation, each with what it is at.
    pub(super) fn render_members(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, danger, hover) = (theme.muted_foreground, theme.danger, theme.list_hover);
        let rows = self.model.members().iter().map(|member| {
            let pane = member.pane;
            let (says, matters) =
                doing(member).unwrap_or_else(|| (member.agent.label().into(), false));
            let says = match member.waiting {
                0 => says,
                waiting => {
                    let waits = match waiting {
                        1 => t!("group.state.waiting.one"),
                        _ => t!("group.state.waiting.other", count = waiting),
                    };
                    format!("{says} · {waits}").into()
                }
            };
            h_flex()
                .id(("group-member", pane.as_u64()))
                .debug_selector({
                    let name = member.name.clone();
                    move || format!("group-member-{name}")
                })
                .role(Role::Button)
                .aria_label(format!("{} · {says}", member.name))
                .w_full()
                .min_w_0()
                .gap_2p5()
                .px_2()
                .py(rems(0.4375))
                .rounded(theme.radius)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.toggle_member(pane, window, cx)),
                )
                .child(portrait(member, 1.75, cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .gap_1p5()
                                .text_size(rems(0.8125))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(member.name.clone()),
                                )
                                .when(member.leader, |this| {
                                    this.child(
                                        div()
                                            .flex_none()
                                            .text_xs()
                                            .text_color(muted)
                                            .child("Leader"),
                                    )
                                })
                                .child(div().flex_1())
                                .children(worked(member).map(|worked| {
                                    div().flex_none().text_xs().text_color(muted).child(worked)
                                })),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_xs()
                                .text_color(if matters { danger } else { muted })
                                .child(says),
                        ),
                )
        });
        let rows: Vec<_> = rows.collect();
        v_flex()
            .id("group-members")
            .debug_selector(|| "group-members".into())
            .flex_none()
            .h_full()
            .w(rems(COLUMN))
            .overflow_y_scroll()
            .border_l_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .px_2()
            .py_2p5()
            .child(
                h_flex()
                    .flex_none()
                    .pl_2()
                    .pr_1()
                    .pb_1p5()
                    .justify_between()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(muted)
                    .child(t!("group.members"))
                    .child(self.render_add_member(cx)),
            )
            .children(rows)
            .into_any_element()
    }

    /// The Members over the conversation, where there is no room beside it.
    pub(super) fn render_strip(&self, cx: &mut Context<Self>) -> AnyElement {
        let marks = self.model.members().iter().map(|member| {
            let pane = member.pane;
            let name = SharedString::from(member.name.clone());
            portrait(member, 1.5, cx)
                .id(("group-mark", pane.as_u64()))
                .debug_selector({
                    let name = name.clone();
                    move || format!("group-member-{name}")
                })
                .role(Role::Button)
                .aria_label(name.clone())
                .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
                .cursor_pointer()
                .on_click(
                    cx.listener(move |this, _, window, cx| this.toggle_member(pane, window, cx)),
                )
        });
        let marks: Vec<_> = marks.collect();
        let theme = cx.theme();
        h_flex()
            .id("group-strip")
            .debug_selector(|| "group-strip".into())
            .flex_none()
            .w_full()
            .overflow_x_scroll()
            .gap_2p5()
            .px_3p5()
            .py_1p5()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .children(marks)
            .child(self.render_add_member(cx))
            .into_any_element()
    }

    /// The Members of a group nobody has written in, large.
    pub(super) fn render_crew(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        let members = self.model.members().iter().map(|member| {
            let pane = member.pane;
            let says = if member.leader {
                "Leader"
            } else {
                member.agent.label()
            };
            v_flex()
                .id(("group-crew", pane.as_u64()))
                .role(Role::Button)
                .aria_label(member.name.clone())
                .items_center()
                .gap_1p5()
                .px_2()
                .py_1p5()
                .rounded(theme.radius)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.toggle_member(pane, window, cx)),
                )
                .child(portrait(member, 2.25, cx))
                .child(div().text_size(rems(0.8125)).child(member.name.clone()))
                .child(div().text_xs().text_color(muted).child(says))
        });
        let members: Vec<_> = members.collect();
        h_flex()
            .w_full()
            .px_4()
            .flex_wrap()
            .justify_center()
            .gap_4()
            .children(members)
            .into_any_element()
    }

    /// The open Member's own Chat.
    pub(super) fn render_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pane = self.open?;
        let member = self.model.members().iter().find(|it| it.pane == pane)?;
        let wide = self.is_wide();
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let (state, matters) = match member.state {
            AgentState::Blocked => (t!("group.state.blocked"), true),
            AgentState::Error => (t!("group.state.failed"), true),
            AgentState::Working => (
                worked(member).map_or_else(|| t!("group.state.working"), Cow::from),
                false,
            ),
            _ => (t!("group.state.idle"), false),
        };
        let close = |id: &'static str, icon: Icon, label: Cow<'static, str>| {
            Button::new(id)
                .debug_selector(move || id.into())
                .flex_none()
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(label.clone())
                .accessibility_label(label)
                .on_click(cx.listener(|this, _, window, cx| this.open_member(None, window, cx)))
        };
        let remove = (!member.leader).then(|| {
            let (view, name) = (cx.weak_entity(), member.name.clone());
            let agent = member.agent.label();
            Button::new("group-member-menu")
                .debug_selector(|| "group-member-menu".into())
                .flex_none()
                .ghost()
                .xsmall()
                .icon(Glyph::EllipsisVertical)
                .tooltip(t!("group.member_menu"))
                .accessibility_label(t!("group.member_menu"))
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    let (view, name) = (view.clone(), name.clone());
                    menu.item(
                        PopupMenuItem::new(t!("group.remove.item"))
                            .icon(Glyph::UserRoundMinus)
                            .on_click(move |_, window, cx| {
                                confirm_remove(&view, name.clone(), agent, window, cx)
                            }),
                    )
                })
        });
        let header = h_flex()
            .flex_none()
            .w_full()
            .min_w_0()
            .h(rems(2.375))
            .gap_2()
            .pl_3()
            .pr_2()
            .border_b_1()
            .border_color(theme.border)
            .text_size(rems(0.8125))
            .when(!wide, |this| {
                let back = Icon::new(IconName::ArrowLeft);
                this.child(close("group-member-back", back, t!("group.back")))
            })
            .child(
                agent_mark(member.agent, theme.foreground)
                    .size_3p5()
                    .flex_none(),
            )
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(member.name.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(muted)
                    .child(member.agent.label()),
            )
            .children(dot(member, cx))
            .child(
                div()
                    .flex_none()
                    .text_color(if matters { theme.danger } else { muted })
                    .child(state),
            )
            .children(remove)
            .when(wide, |this| {
                let shut = Icon::new(IconName::Close);
                this.child(close("group-member-close", shut, t!("group.close_member")))
            });
        let files = (self.open_chat())
            .and_then(|chat| self.takes_files(pane, chat.read(cx).focus_handle(cx)));
        let chat = self.open_chat().map(|chat| {
            let size = StyleRefinement::default().size_full();
            cached_unless_a11y(chat.clone().into(), size, window)
        });
        Some(
            v_flex()
                .debug_selector(|| "group-panel".into())
                .h_full()
                .min_w_0()
                .map(|this| {
                    if wide {
                        this.flex_none()
                            .w(relative(PANEL))
                            .border_l_1()
                            .border_color(theme.border)
                    } else {
                        this.flex_1()
                    }
                })
                .child(header)
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .children(chat)
                        .children(files),
                )
                .into_any_element(),
        )
    }
}

fn confirm_remove(
    view: &WeakEntity<GroupView>,
    name: String,
    agent: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let confirm = DangerConfirm::new(
        t!("group.remove.title", name = name),
        t!("group.remove.message", agent = agent),
        t!("group.remove.submit"),
    );
    let remove = move |this: &mut GroupView, _: &mut Window, cx: &mut Context<GroupView>| {
        let (target, member) = (target(this.pane), name.clone());
        let remove = GroupMemberRemove { target, member };
        this.ask_group(GroupRequest::RemoveGroupMember(remove), cx);
    };
    confirm_danger(view.clone(), confirm, remove, window, cx);
}
