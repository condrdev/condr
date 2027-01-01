//! Who is at work, where a group chat's conversation ends (ADR 0120): a Member the person
//! waits for stands where its answer will, as the head that answer gets, and the others share
//! one line, which opens into one for each.

use super::super::entries::chevron;
use super::at_work;
use super::members::{doing, dot, worked};
use super::view::{GroupView, Row};
use crate::widgets::icons::agent_mark;
use condr_core::group::GroupMemberState;
use condr_core::{AgentState, PaneId};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

/// How many of those who share a line have their mark on it.
const MARKS: usize = 3;

/// Works for someone other than the person, or for nobody that waits.
fn is_other(member: &&GroupMemberState) -> bool {
    member.state == AgentState::Working && !member.awaited
}

impl GroupView {
    /// What follows all that was said.
    pub(super) fn rows_at_work(&self) -> impl Iterator<Item = Row> + '_ {
        let members = self.model.members().iter();
        let awaited = members
            .clone()
            .filter(|member| member.awaited && super::members::is_busy(member))
            .map(|member| Row::Awaited(member.pane));
        let others = members.clone().any(|member| is_other(&member));
        awaited.chain(others.then_some(Row::Others))
    }

    /// A Member whose answer the person waits for.
    pub(super) fn render_awaited(&self, pane: PaneId, cx: &mut Context<Self>) -> AnyElement {
        let member = self.model.members().iter().find(|it| it.pane == pane);
        h_flex()
            .debug_selector(|| "group-awaited".into())
            .w_full()
            .min_w_0()
            .children(member.map(|member| self.render_line(member, cx)))
            .into_any_element()
    }

    /// Has each of the others say what it is at, or none.
    pub(in crate::app) fn open_others(&mut self, cx: &mut Context<Self>) {
        self.others_open = !self.others_open;
        self.remeasure_last();
        cx.notify();
    }

    /// Everyone else at work.
    pub(super) fn render_others(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let members = self.model.members().iter().filter(is_other);
        let members: Vec<&GroupMemberState> = members.collect();
        let names: Vec<String> = members.iter().map(|member| member.name.clone()).collect();
        let open = self.others_open;
        let marks = members.iter().take(MARKS).enumerate().map(|(ix, member)| {
            h_flex()
                .flex_none()
                .size(rems(1.125))
                .justify_center()
                .rounded(px(5.))
                .border_1()
                .border_color(theme.background)
                .bg(theme.secondary)
                .when(ix > 0, |this| this.ml(px(-4.)))
                .child(agent_mark(member.agent, theme.foreground).size(rems(0.6875)))
        });
        let (foreground, says) = (theme.foreground, at_work(&names).unwrap_or_default());
        let line = h_flex()
            .id("group-others")
            .debug_selector(|| "group-others".into())
            .role(Role::Button)
            .aria_label(format!("{} · {says}", t!("group.state.working")))
            .aria_expanded(open)
            .min_w_0()
            .max_w_full()
            .gap_1p5()
            .text_xs()
            .text_color(theme.muted_foreground)
            .cursor_pointer()
            .hover(move |style| style.text_color(foreground))
            .on_click(cx.listener(|this, _, _, cx| this.open_others(cx)))
            .child(h_flex().flex_none().children(marks))
            .children(members.first().and_then(|member| dot(member, cx)))
            .child(div().min_w_0().truncate().child(says))
            .child(chevron(open));
        let each = open.then(|| {
            let lines = members.iter().map(|member| self.render_line(member, cx));
            let lines: Vec<_> = lines.collect();
            v_flex()
                .debug_selector(|| "group-others-each".into())
                .w_full()
                .min_w_0()
                .items_start()
                .pt_2()
                .pl_1()
                .gap_1p5()
                .children(lines)
        });
        v_flex()
            .w_full()
            .min_w_0()
            .items_start()
            .child(line)
            .children(each)
            .into_any_element()
    }

    /// One Member, what it is at and for how long, which opens its Chat. It is as high as the
    /// head of what was said, which takes its place.
    fn render_line(&self, member: &GroupMemberState, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let pane = member.pane;
        let (says, matters) = doing(member).unwrap_or_default();
        let group = SharedString::from(format!("group-at-work-{}", pane.as_u64()));
        h_flex()
            .id(("group-at-work", pane.as_u64()))
            .debug_selector({
                let name = member.name.clone();
                move || format!("group-at-work-{name}")
            })
            .group(group.clone())
            .role(Role::Button)
            .aria_label(format!("{} · {says}", member.name))
            .min_w_0()
            .max_w_full()
            .min_h(rems(1.25))
            .gap_1p5()
            .text_xs()
            .text_color(theme.muted_foreground)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_member(Some(pane), window, cx);
            }))
            .child(
                agent_mark(member.agent, theme.foreground)
                    .size_3p5()
                    .flex_none(),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(rems(0.8125))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .group_hover(group, |style| style.underline())
                    .child(member.name.clone()),
            )
            .children(dot(member, cx))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(matters, |this| this.text_color(theme.danger))
                    .child(says),
            )
            .children(worked(member).map(|worked| div().flex_none().child(format!("· {worked}"))))
    }
}
