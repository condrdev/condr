//! A Pane's conversation from a terminal to a Chat and back (ADR 0115): the header's button
//! and the menu's item, the wait for a CLI that still holds the conversation, and what to do
//! about a terminal whose Agent did not start. A Chat says that itself.

use super::chat::{BY, Tone, problem_box};
use super::new_chat::chat_menu_item;
use super::*;
use crate::widgets::dialogs::{DangerConfirm, confirm_danger};
use crate::widgets::spinner::spinner;
use condr_core::AgentState;
use condr_core::protocol::{AgentSwitch, AgentSwitchProgress, ChatRequest, Failure, kind};
use rust_i18n::t;
use std::borrow::Cow;

/// A switch this Client asked for.
struct Switch {
    agent: AgentKind,
    state: SwitchState,
}

enum SwitchState {
    UnderWay {
        id: u64,
        /// The old side's CLI still holds the conversation.
        waiting: bool,
    },
    /// The conversation is the terminal's, and its Agent did not start.
    Failed(String),
}

#[derive(Default)]
pub(super) struct DeviceSwitches(HashMap<PaneId, Switch>);

impl DeviceSwitches {
    /// The switches go on, and nobody here hears of them.
    pub(super) fn connection_closed(&mut self) {
        self.0.clear();
    }
}

/// For the screenshots, whose Server knows of no switch.
#[cfg(all(feature = "test-support", target_os = "macos"))]
impl DeviceSwitches {
    pub(super) fn put_waiting(&mut self, pane: PaneId, agent: AgentKind) {
        let state = SwitchState::UnderWay {
            id: 0,
            waiting: true,
        };
        self.0.insert(pane, Switch { agent, state });
    }

    pub(super) fn put_failed(&mut self, pane: PaneId, agent: AgentKind, reason: &str) {
        let state = SwitchState::Failed(reason.into());
        self.0.insert(pane, Switch { agent, state });
    }
}

/// Where a Pane's conversation can go on instead.
#[derive(Clone)]
pub(super) struct Way {
    to_chat: bool,
    /// Why not now.
    reason: Option<SharedString>,
    under_way: bool,
}

impl Way {
    #[cfg(test)]
    pub(super) fn is_open(&self) -> bool {
        self.reason.is_none() && !self.under_way
    }

    fn label(&self) -> SharedString {
        if self.to_chat {
            t!("agent_switch.to_chat").into()
        } else {
            t!("agent_switch.to_terminal").into()
        }
    }
}

impl Condr {
    /// `None` for a Pane without an Agent, or with one that does not switch.
    pub(super) fn switch_way(&self, key: ConnectionKey, pane: PaneId) -> Option<Way> {
        let connection = self.connection(key)?;
        let content = connection.session()?.pane(pane)?;
        let running = connection.model.agents().get(&pane);
        let (to_chat, agent, said) = match content.chat() {
            Some(chat) => (false, chat.agent, connection.chat_begun(pane, chat)),
            None => {
                let running = running?;
                (true, running.kind, running.session_id.is_some())
            }
        };
        // A Device that shows a Chat can have one.
        if (to_chat && !connection.chats.supported) || !agent.chat()?.switches {
            return None;
        }
        let state = running.map(|running| running.state);
        let reason = match state {
            Some(AgentState::Unknown) if to_chat => Some(t!("agent_switch.needs_hooks")),
            Some(AgentState::Working | AgentState::Blocked) => {
                Some(t!("agent_switch.busy", agent = agent.label()))
            }
            // Before its first prompt, or its hooks are not there to say it.
            _ if !said && to_chat => Some(t!("agent_switch.not_reported")),
            _ if !said => Some(t!("agent_switch.nothing_said")),
            _ => None,
        };
        Some(Way {
            to_chat,
            reason: reason.map(SharedString::from),
            under_way: connection
                .switches
                .0
                .get(&pane)
                .is_some_and(|switch| matches!(switch.state, SwitchState::UnderWay { .. })),
        })
    }

    pub(super) fn switch_agent(
        &mut self,
        key: ConnectionKey,
        pane: PaneId,
        to_chat: bool,
        end_others: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let agent = connection
            .model
            .agents()
            .get(&pane)
            .map(|agent| agent.kind)
            .or_else(|| Some(connection.switches.0.get(&pane)?.agent))
            .or_else(|| Some(connection.session()?.pane(pane)?.chat()?.agent));
        let request = AgentSwitch {
            pane,
            to_chat,
            end_others,
            by: BY,
        };
        if let Some(agent) = agent
            && let Some(id) = connection.outbox.call(ChatRequest::SwitchAgent(request))
        {
            let state = SwitchState::UnderWay { id, waiting: false };
            connection.switches.0.insert(pane, Switch { agent, state });
            cx.notify();
        }
    }

    pub(super) fn agent_switched(
        &mut self,
        key: ConnectionKey,
        id: u64,
        request: AgentSwitch,
        outcome: Result<AgentSwitchProgress, Failure>,
        cx: &mut Context<Self>,
    ) {
        let Some(switches) = self
            .connection_mut(key)
            .map(|connection| &mut connection.switches.0)
        else {
            return;
        };
        let Some(switch) = switches.get_mut(&request.pane) else {
            return;
        };
        let SwitchState::UnderWay {
            id: current,
            waiting,
        } = &mut switch.state
        else {
            return;
        };
        if *current != id {
            return;
        }
        cx.notify();
        let failure = match outcome {
            Ok(AgentSwitchProgress::Done) => {
                switches.remove(&request.pane);
                return;
            }
            Ok(step) => {
                *waiting = step == AgentSwitchProgress::Waiting;
                return;
            }
            Err(failure) => failure,
        };
        if failure.is(kind::SWITCH_FAILED) && !request.to_chat {
            switch.state = SwitchState::Failed(failure.message);
            return;
        }
        switches.remove(&request.pane);
        if failure.is(kind::OTHER_PROCESSES) {
            let others = failure.details.get("processes").cloned();
            self.confirm_switch(key, request, others.unwrap_or_default(), cx);
        } else if !failure.is(kind::SWITCH_FAILED) {
            self.report_error(failure.message, cx);
        }
    }

    fn confirm_switch(
        &self,
        key: ConnectionKey,
        request: AgentSwitch,
        others: String,
        cx: &mut Context<Self>,
    ) {
        let (owner, handle) = (cx.weak_entity(), self.active_view().handle);
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let (title, description) = if request.to_chat {
                    (
                        t!("agent_switch.confirm.to_chat"),
                        t!("agent_switch.confirm.terminal_ends", processes = others),
                    )
                } else {
                    (
                        t!("agent_switch.confirm.to_terminal"),
                        t!("agent_switch.confirm.chat_ends", processes = others),
                    )
                };
                let confirm = DangerConfirm::new(title, description, t!("agent_switch.confirm.ok"));
                let switch = move |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    app.switch_agent(key, request.pane, request.to_chat, true, cx);
                };
                confirm_danger(owner, confirm, switch, window, cx);
            });
        });
    }

    /// Goes on with the old side where that still can; it comes back by itself.
    fn cancel_switch(&mut self, key: ConnectionKey, pane: PaneId, cx: &mut Context<Self>) {
        if let Some(connection) = self.connection_mut(key)
            && let Some(Switch {
                state: SwitchState::UnderWay { id, .. },
                ..
            }) = connection.switches.0.remove(&pane)
        {
            connection.outbox.send(ClientMessage::Cancel { id });
        }
        cx.notify();
    }

    /// Over the Pane's foot, so that a terminal keeps its size: the wait, or what went wrong.
    pub(super) fn render_switch(
        &self,
        key: ConnectionKey,
        pane: PaneId,
        owner: &WeakEntity<Self>,
        cx: &App,
    ) -> Option<AnyElement> {
        let connection = self.connection(key)?;
        let switch = connection.switches.0.get(&pane)?;
        let agent = switch.agent.label();
        let button =
            |id: &'static str,
             label: Cow<'static, str>,
             act: fn(&mut Self, ConnectionKey, PaneId, &mut Context<Self>)| {
                let owner = owner.clone();
                Button::new(id)
                    .debug_selector(move || id.into())
                    .flex_none()
                    .outline()
                    .small()
                    .label(label)
                    .on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |app, cx| act(app, key, pane, cx));
                    })
            };
        let theme = cx.theme();
        let card = match &switch.state {
            SwitchState::UnderWay { waiting: false, .. } => return None,
            SwitchState::UnderWay { .. } => h_flex()
                .debug_selector(|| "agent-switch-waiting".into())
                .w_full()
                .gap_2p5()
                .px_3()
                .py(rems(0.5625))
                .border_1()
                .border_color(theme.border)
                .rounded(theme.radius)
                .text_size(rems(0.8125))
                .child(spinner(theme.muted_foreground).size_4().flex_none())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(t!("agent_switch.waiting", agent = agent)),
                )
                .child(button(
                    "agent-switch-cancel",
                    t!("dialogs.cancel"),
                    Self::cancel_switch,
                )),
            // It came up after all, or the person started one.
            SwitchState::Failed(_) if connection.model.agents().contains_key(&pane) => return None,
            SwitchState::Failed(message) => {
                let title = t!("chat.problem.start_failed", agent = agent);
                problem_box(
                    "agent-switch",
                    title,
                    Some(message.clone()),
                    Tone::Danger,
                    cx,
                )
                .debug_selector(|| "agent-switch-failed".into())
                .child(button(
                    "agent-switch-back",
                    t!("agent_switch.back_to_chat"),
                    |app, key, pane, cx| app.switch_agent(key, pane, true, false, cx),
                ))
                .child(button(
                    "agent-switch-retry",
                    t!("chat.retry"),
                    |app, key, pane, cx| app.switch_agent(key, pane, false, false, cx),
                ))
            }
        };
        Some(
            h_flex()
                .absolute()
                .bottom_2()
                .left_2()
                .right_2()
                .justify_center()
                .child(
                    card.max_w(rems(40.))
                        .bg(theme.popover)
                        .shadow_md()
                        .occlude(),
                )
                .into_any_element(),
        )
    }
}

/// The header's button, at the same place on both sides.
pub(super) fn switch_button(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    pane_id: PaneId,
    way: &Way,
    can_mutate: bool,
) -> Button {
    let (owner, to_chat, label) = (owner.clone(), way.to_chat, way.label());
    Button::new(format!("pane-switch-{key}-{}", pane_id.as_u64()))
        .icon(if to_chat {
            Glyph::MessageSquare
        } else {
            Glyph::SquareTerminal
        })
        .xsmall()
        .ghost()
        .tab_stop(false)
        .tooltip(way.reason.clone().unwrap_or_else(|| label.clone()))
        .accessibility_label(label)
        .debug_selector(move || format!("pane-switch-{}", pane_id.as_u64()))
        .loading(way.under_way)
        .disabled(!can_mutate || way.reason.is_some())
        .on_click(move |_, _, cx| {
            let _ = owner.update(cx, |app, cx| {
                app.set_target_pane(key, pane_id, cx);
                app.switch_agent(key, pane_id, to_chat, false, cx);
            });
        })
}

pub(super) fn switch_item(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    pane_id: PaneId,
    way: &Way,
    can_mutate: bool,
) -> PopupMenuItem {
    let (owner, to_chat) = (owner.clone(), way.to_chat);
    let item = chat_menu_item(way.label(), way.reason.clone());
    let item = if can_mutate && !way.under_way {
        item
    } else {
        item.disabled(true)
    };
    item.on_click(move |_, _, cx| {
        let _ = owner.update(cx, |app, cx| {
            app.switch_agent(key, pane_id, to_chat, false, cx)
        });
    })
}
