//! What stands below a group chat's conversation (ADR 0120): the messages that wait and why
//! nothing goes on, what a Member asks, and the composer, which says whom the message goes to.

use super::super::completion::Completes as _;
use super::super::composer::{Composes as _, FRAME_RADIUS};
use super::super::entries::sender_name;
use super::super::foot::{image_mark, one_line, queue_row};
use super::super::pickers::Adds as _;
use super::super::view::ChatView;
use super::device::target;
use super::entries::{author, list};
use super::view::GroupView;
use crate::app::new_chat::item_with_aside;
use crate::widgets::dropdown::capped_dropdown;
use crate::widgets::icons::agent_mark;
use crate::widgets::problem_box::{Tone, problem_box};
use condr_client::group::Goes;
use condr_core::chat::{EntryId, plain_text};
use condr_core::group::{GroupPause, GroupQueued, MAX_WAKES};
use condr_core::protocol::GroupRequest;
use condr_core::{AgentState, PaneId};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Enter, Escape, IndentInline, MoveDown, MoveUp};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

/// The most of the messages that wait is seen at once, in rems.
const TRAY_MAX_HEIGHT: f32 = 10.;
/// The most of the window what a Member asks takes before it scrolls.
const ASKED_MAX_SHARE: f32 = 0.5;

/// A Request by its Member, or that Member's question of trust.
pub(super) type Asked = (PaneId, Option<EntryId>);

impl GroupView {
    pub(super) fn render_foot(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let problem = self.render_problem(cx);
        let tray = self.render_tray(cx);
        let asked = self.render_asked(window, cx);
        let composer = self.render_composer(window, cx);
        v_flex()
            .debug_selector(|| "group-foot".into())
            .w_full()
            .min_w_0()
            .gap_2()
            .children(problem)
            .children(tray)
            .children(asked)
            .child(composer)
    }

    /// Why what happens there is not shown any more.
    fn render_problem(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let reason = self.watch_failed.as_ref()?.to_string();
        let title = t!("group.watch_failed");
        Some(
            problem_box("group", title, Some(reason), Tone::Danger, cx)
                .debug_selector(|| "group-problem".into())
                .child(
                    Button::new("group-watch-again")
                        .debug_selector(|| "group-watch-again".into())
                        .flex_none()
                        .outline()
                        .small()
                        .label(t!("chat.retry"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let (key, pane) = (this.key, this.pane);
                            this.watch_failed = None;
                            let _ = this
                                .owner
                                .update(cx, |app, _| app.watch_group_again(key, pane));
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    /// Why the group gives nobody anything, and what waits.
    fn render_tray(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.model.state()?;
        let paused = state.paused.map(|pause| self.render_paused(pause, cx));
        let queued = state.queue.iter();
        let queued: Vec<Div> = queued
            .map(|queued| self.render_queued(queued, cx))
            .collect();
        let sending = self.sending.iter().filter(|sending| sending.queued);
        let sending = sending.map(|sending| {
            queue_row(cx)
                .opacity(0.6)
                .child(Icon::new(Glyph::Clock).size_3p5().flex_none())
                .children(image_mark(&sending.parts))
                .child(one_line(plain_text(&sending.parts)))
        });
        let rows: Vec<Div> = paused.into_iter().chain(queued).chain(sending).collect();
        let theme = cx.theme();
        (!rows.is_empty()).then(|| {
            v_flex()
                .id("group-tray")
                .debug_selector(|| "group-tray".into())
                .w_full()
                .max_h(rems(TRAY_MAX_HEIGHT))
                .overflow_y_scroll()
                .border_1()
                .border_color(theme.border)
                .rounded(FRAME_RADIUS)
                .bg(theme.muted.opacity(0.5))
                .text_size(rems(0.8125))
                .children(
                    rows.into_iter()
                        .enumerate()
                        .map(|(ix, row)| row.when(ix > 0, |row| row.border_t_1())),
                )
                .into_any_element()
        })
    }

    fn render_paused(&self, pause: GroupPause, cx: &mut Context<Self>) -> Div {
        let says = match pause {
            GroupPause::Wakes => t!("group.paused.wakes", count = MAX_WAKES),
            GroupPause::Restarted => t!("group.paused.restarted"),
            GroupPause::Stopped => t!("group.paused.stopped"),
        };
        queue_row(cx)
            .debug_selector(|| "group-paused".into())
            .child(Icon::new(Glyph::Pause).size_3p5().flex_none())
            .child(one_line(says.into_owned()))
            .child(
                Button::new("group-continue")
                    .debug_selector(|| "group-continue".into())
                    .flex_none()
                    .outline()
                    .xsmall()
                    .label(t!("chat.continue"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ask_group(GroupRequest::ContinueGroup(target(this.pane)), cx);
                    })),
            )
    }

    fn render_queued(&self, queued: &GroupQueued, cx: &mut Context<Self>) -> Div {
        let message = &queued.message;
        let id = message.id;
        let from = (!message.from.is_user_in_app()).then(|| sender_name(&message.from));
        let muted = cx.theme().muted_foreground;
        let aside = |says: SharedString| div().flex_none().text_color(muted).child(says);
        queue_row(cx)
            .debug_selector(|| "group-queued".into())
            .child(
                Icon::new(from.as_ref().map_or(Glyph::Clock, |(icon, _)| *icon))
                    .size_3p5()
                    .flex_none(),
            )
            .children(from.map(|(_, name)| aside(name)))
            .children(image_mark(&message.parts))
            .child(one_line(plain_text(&message.parts)))
            .child(aside(
                t!("group.waits_for", names = list(&message.to)).into(),
            ))
            .child(
                Button::new(SharedString::from(format!("group-take-back-{id}")))
                    .debug_selector(|| "group-take-back".into())
                    .flex_none()
                    .ghost()
                    .xsmall()
                    .icon(Glyph::Undo2)
                    .tooltip(t!("chat.queue.take_back"))
                    .accessibility_label(t!("chat.queue.take_back"))
                    .on_click(cx.listener(move |this, _, _, cx| this.take_back(id, cx))),
            )
    }

    /// What the Members ask the person, the oldest first, and whether that is all of it: a Chat
    /// may be on its way. What the open one asks is in its Chat.
    fn asking(&self, cx: &App) -> (Vec<(Asked, Entity<ChatView>)>, bool) {
        let members = self.model.members().iter();
        let blocked = members.filter(|member| member.state == AgentState::Blocked);
        let others = blocked.filter(|member| self.open != Some(member.pane));
        let mut all = true;
        let mut asking = Vec::new();
        for member in others {
            let chat = self.chats.get(&member.pane).map(|(chat, _)| chat);
            let asks = chat.and_then(|chat| Some((chat.read(cx).asks_since()?, chat.clone())));
            all &= asks.is_some();
            if let Some(((since, request), chat)) = asks {
                asking.push((since, (member.pane, request), chat));
            }
        }
        asking.sort_by_key(|(since, (pane, _), _)| (*since, *pane));
        let asking = asking.into_iter().map(|(_, asked, chat)| (asked, chat));
        (asking.collect(), all)
    }

    /// What a Member asks, with the way to what the others do.
    fn render_asked(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (asking, all) = self.asking(cx);
        let mut asked = asking.iter().map(|(asked, _)| Some(asked));
        let at = asked.position(|asked| asked == self.asked.as_ref());
        // It stays until it is answered, whatever sorts before it meanwhile.
        if at.is_none() && all {
            self.asked = asking.first().map(|(asked, _)| asked.clone());
        }
        let at = at.unwrap_or(0);
        let drawn = asking.get(at).map(|((pane, _), chat)| {
            let asked = chat.update(cx, |chat, cx| chat.render_asked(window, cx));
            (*pane, asked, chat.read(cx).form_focus(cx))
        });
        let form = drawn.as_ref().and_then(|(_, _, form)| form.clone());
        // Answered, or another took its place: the keyboard was in it.
        let before = std::mem::replace(&mut self.form, form.clone());
        if let Some(before) = before.filter(|before| Some(before) != form.as_ref())
            && before.contains_focused(window, cx)
        {
            let next = form.unwrap_or_else(|| self.composer.input.focus_handle(cx));
            window.defer(cx, move |window, cx| next.focus(window, cx));
        }
        let (pane, asked, _) = drawn?;
        let member = self.model.members().iter().find(|it| it.pane == pane)?;
        let theme = cx.theme();
        let total = asking.len();
        let turn = |id: &'static str, icon: IconName, label: SharedString, to: usize| {
            let to = asking[to].0.clone();
            Button::new(id)
                .debug_selector(move || id.into())
                .flex_none()
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(label.clone())
                .accessibility_label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.asked = Some(to.clone());
                    cx.notify();
                }))
        };
        let pager = (total > 1).then(|| {
            h_flex()
                .flex_none()
                .gap_0p5()
                .text_color(theme.muted_foreground)
                .child(turn(
                    "group-asked-before",
                    IconName::ChevronLeft,
                    t!("group.asked.before").into(),
                    (at + total - 1) % total,
                ))
                .child(format!("{}/{total}", at + 1))
                .child(turn(
                    "group-asked-next",
                    IconName::ChevronRight,
                    t!("group.asked.next").into(),
                    (at + 1) % total,
                ))
        });
        let head = h_flex()
            .w_full()
            .min_w_0()
            .min_h(rems(1.5))
            .px_1()
            .gap_1p5()
            .text_size(rems(0.8125))
            .child(
                agent_mark(member.agent, theme.foreground)
                    .size_3p5()
                    .flex_none(),
            )
            .child(
                div()
                    .id("group-asked-by")
                    .debug_selector(|| "group-asked-by".into())
                    .role(Role::Button)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .cursor_pointer()
                    .hover(|style| style.underline())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_member(Some(pane), window, cx)
                    }))
                    .child(member.name.clone()),
            )
            .children(pager);
        Some(
            v_flex()
                .debug_selector(|| "group-asked".into())
                .w_full()
                .min_w_0()
                .gap_1()
                .child(head)
                .child(
                    div()
                        .id(("group-asked", pane.as_u64()))
                        .w_full()
                        .max_h(window.viewport_size().height * ASKED_MAX_SHARE)
                        .overflow_y_scroll()
                        .child(asked),
                )
                .into_any_element(),
        )
    }

    /// What the message being written replies to.
    fn render_reply(&self, cx: &mut Context<Self>) -> Option<Div> {
        let reply = self.reply.as_ref()?;
        let mut line = author(&reply.author).to_string();
        // It may be among those that are not here any more.
        if let Some(message) = self.model.message(reply.entry) {
            line = format!("{line}: {}", plain_text(&message.parts));
        }
        Some(
            h_flex()
                .debug_selector(|| "group-replying".into())
                .w_full()
                .min_w_0()
                .pl_3p5()
                .pr_2()
                .pt_1p5()
                .gap_1p5()
                .text_size(rems(0.8125))
                .text_color(cx.theme().muted_foreground)
                .child(Icon::new(Glyph::Reply).size_3p5().flex_none())
                .child(one_line(line))
                .child(
                    Button::new("group-reply-cancel")
                        .debug_selector(|| "group-reply-cancel".into())
                        .flex_none()
                        .ghost()
                        .xsmall()
                        .icon(Glyph::X)
                        .tooltip(t!("group.reply_cancel"))
                        .accessibility_label(t!("group.reply_cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reply = None;
                            cx.notify();
                        })),
                ),
        )
    }

    /// Whom the message goes to, as it is written now; choosing another names it first.
    fn render_goes(&self, cx: &mut Context<Self>) -> AnyElement {
        let goes = self.goes(&self.composer.draft(cx));
        let muted = cx.theme().muted_foreground;
        let (says, mark) = match &goes {
            Goes::Everyone => (t!("group.goes.everyone"), None),
            Goes::To(names) => {
                let one = names.first().filter(|_| names.len() == 1);
                let one = one.and_then(|name| self.model.member(name));
                (
                    t!("group.goes.to", names = list(names)),
                    one.map(|member| agent_mark(member.agent, muted)),
                )
            }
        };
        let view = cx.weak_entity();
        let people = self.people_named("");
        let button = Button::new("group-goes")
            .debug_selector(|| "group-goes".into())
            .ghost()
            .small()
            .map(|this| match mark {
                Some(mark) => this.icon(mark),
                None => this.icon(Glyph::UserRoundGroup),
            })
            .label(says)
            .tooltip(t!("group.goes.choose"))
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, cx| {
                let muted = cx.theme().muted_foreground;
                people.iter().fold(menu, |menu, person| {
                    let (view, name) = (view.clone(), person.name.clone());
                    let mark = match person.agent {
                        Some(agent) => agent_mark(agent, muted),
                        None => Icon::new(Glyph::UserRoundGroup).text_color(muted),
                    };
                    let item = item_with_aside(person.name.clone(), person.says.clone());
                    menu.item(item.icon(mark).on_click(move |_, window, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.address(&name, window, cx);
                        });
                    }))
                })
            });
        capped_dropdown(button).into_any_element()
    }

    /// Has the message begin with `@name`, in place of those it begins with.
    fn address(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let names = self.names();
        let names: Vec<String> = names.into_iter().map(str::to_owned).collect();
        self.composer.address(name, &names, window, cx);
        self.draft_changed(cx);
        self.composer.input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn render_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ready = self.can_send(cx);
        let reply = self.render_reply(cx);
        let attached = self.render_attached(false, cx);
        let completion = self.render_completion(cx);
        let add = self.render_add(cx);
        let goes = self.render_goes(cx);
        let send = self.send_button(ready, cx);
        self.composer_frame(window, cx)
            .debug_selector(|| "group-composer".into())
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                if this.move_completion(false, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                if this.move_completion(true, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, enter: &Enter, window, cx| {
                if !enter.secondary && !enter.shift && this.take_completion(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this.take_completion(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.composer.completion.take().is_some() {
                    cx.notify();
                } else if this.composer.input.read(cx).is_composing() {
                    return;
                } else if this.reply.take().is_some() {
                    cx.notify();
                } else if this.open.is_some() {
                    this.open_member(None, window, cx);
                } else {
                    return;
                }
                cx.stop_propagation();
            }))
            .children(reply)
            .children(attached)
            .child(self.render_text(window, cx))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .px(px(6.))
                    .pb(px(6.))
                    .child(div().flex_none().child(add))
                    .child(h_flex().flex_1().min_w_0().child(goes))
                    .child(div().flex_none().child(send.rounded(px(999.)))),
            )
            .children(completion)
            .into_any_element()
    }
}
