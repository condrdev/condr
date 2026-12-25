//! A Pane's conversation from a terminal to a Chat and back (ADR 0115): the header's button
//! and the menu's item, the wait for a CLI that still holds the conversation, and what to do
//! about a terminal whose Agent did not start. A Chat says that itself.

use super::chat::{BY, Tone, problem_box};
use super::new_chat::{OpensAs, item_with_reason};
use super::outbox::Outbox;
use super::*;
use crate::widgets::dialogs::{DangerConfirm, confirm_danger};
use crate::widgets::spinner::spinner;
use condr_core::AgentState;
use condr_core::protocol::{AgentSwitch, AgentSwitchProgress, ChatRequest, Failure, kind};
use rust_i18n::t;
use std::borrow::Cow;

/// The switches this Client asked a Device for, one at most for each Pane.
#[derive(Default)]
pub(super) struct DeviceSwitches {
    panes: HashMap<PaneId, Switch>,
}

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

/// What an answer leaves to do.
#[derive(Debug, PartialEq)]
enum Answered {
    /// Nobody waits for that switch any more.
    Stale,
    /// What the Pane shows of it changed.
    Shown,
    /// It would end these too.
    EndsOthers(String),
    Refused(String),
}

impl DeviceSwitches {
    /// Asks for `request`; `agent` is the one that switches, where that is known, else the
    /// one of the switch before. Whether it went.
    fn begin(
        &mut self,
        outbox: &mut Outbox,
        agent: Option<AgentKind>,
        request: AgentSwitch,
    ) -> bool {
        let Some(agent) = agent.or_else(|| Some(self.panes.get(&request.pane)?.agent)) else {
            return false;
        };
        let Some(id) = outbox.call(ChatRequest::SwitchAgent(request)) else {
            return false;
        };
        let state = SwitchState::UnderWay { id, waiting: false };
        self.panes.insert(request.pane, Switch { agent, state });
        true
    }

    fn answered(
        &mut self,
        id: u64,
        request: AgentSwitch,
        outcome: Result<AgentSwitchProgress, Failure>,
    ) -> Answered {
        let Some(switch) = self.panes.get_mut(&request.pane) else {
            return Answered::Stale;
        };
        let SwitchState::UnderWay {
            id: current,
            waiting,
        } = &mut switch.state
        else {
            return Answered::Stale;
        };
        if *current != id {
            return Answered::Stale;
        }
        let failure = match outcome {
            Ok(AgentSwitchProgress::Done) => {
                self.panes.remove(&request.pane);
                return Answered::Shown;
            }
            Ok(step) => {
                *waiting = step == AgentSwitchProgress::Waiting;
                return Answered::Shown;
            }
            Err(failure) => failure,
        };
        let half_done = failure.is(kind::SWITCH_FAILED);
        if half_done && !request.to_chat {
            switch.state = SwitchState::Failed(failure.message);
            return Answered::Shown;
        }
        self.panes.remove(&request.pane);
        if failure.is(kind::OTHER_PROCESSES) {
            let others = failure.details.get("processes").cloned();
            Answered::EndsOthers(others.unwrap_or_default())
        } else if half_done {
            // The Chat says it itself.
            Answered::Shown
        } else {
            Answered::Refused(failure.message)
        }
    }

    /// Goes on with the old side where that still can; it comes back by itself.
    fn cancel(&mut self, outbox: &Outbox, pane: PaneId) {
        if self.is_under_way(pane)
            && let Some(Switch {
                state: SwitchState::UnderWay { id, .. },
                ..
            }) = self.panes.remove(&pane)
        {
            outbox.send(ClientMessage::Cancel { id });
        }
    }

    fn is_under_way(&self, pane: PaneId) -> bool {
        self.panes
            .get(&pane)
            .is_some_and(|switch| matches!(switch.state, SwitchState::UnderWay { .. }))
    }

    /// An Agent is in `pane`: the one that did not start came up after all, or the person
    /// started one, so nothing is left to be done about it.
    pub(super) fn agent_runs(&mut self, pane: PaneId) {
        if !self.is_under_way(pane) {
            self.panes.remove(&pane);
        }
    }

    /// Lets go of the Panes that closed.
    pub(super) fn retain(&mut self, open: &HashSet<PaneId>) {
        self.panes.retain(|pane, _| open.contains(pane));
    }

    /// The switches go on, and nobody here hears of them.
    pub(super) fn connection_closed(&mut self) {
        self.panes.clear();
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
        self.panes.insert(pane, Switch { agent, state });
    }

    pub(super) fn put_failed(&mut self, pane: PaneId, agent: AgentKind, reason: &str) {
        let state = SwitchState::Failed(reason.into());
        self.panes.insert(pane, Switch { agent, state });
    }
}

/// Where a Pane's conversation can go on instead.
#[derive(Clone)]
pub(super) struct SwitchOffer {
    to: OpensAs,
    /// Why not now.
    reason: Option<SharedString>,
    under_way: bool,
}

impl SwitchOffer {
    #[cfg(test)]
    pub(super) fn is_open(&self) -> bool {
        self.reason.is_none() && !self.under_way
    }

    fn label(&self) -> SharedString {
        match self.to {
            OpensAs::Chat => t!("agent_switch.to_chat").into(),
            OpensAs::Terminal => t!("agent_switch.to_terminal").into(),
        }
    }
}

impl Condr {
    /// `None` for a Pane without an Agent, or with one that does not switch.
    pub(super) fn switch_offer(
        &self,
        key: ConnectionKey,
        pane: PaneId,
        cx: &App,
    ) -> Option<SwitchOffer> {
        let connection = self.connection(key)?;
        let content = connection.session()?.pane(pane)?;
        let running = connection.model.agents().get(&pane);
        let (to, agent, said) = match content.chat() {
            Some(chat) => (
                OpensAs::Terminal,
                chat.agent,
                connection.chat_begun(pane, chat),
            ),
            None => {
                let running = running?;
                (OpensAs::Chat, running.kind, running.session_id.is_some())
            }
        };
        let to_chat = to == OpensAs::Chat;
        // A Device that shows a Chat can have one.
        if (to_chat && !connection.chats.supported) || !agent.chat()?.switches {
            return None;
        }
        let state = running.map(|running| running.state);
        // Codex asks in a message, or offers a plan, and its Turn ends all the same.
        let busy = match state {
            Some(AgentState::Working) => true,
            Some(AgentState::Blocked) => !self
                .chat_view(key, pane)
                .is_some_and(|chat| chat.read(cx).asks_without_waiting()),
            _ => false,
        };
        let reason = match state {
            Some(AgentState::Unknown) if to_chat => Some(t!("agent_switch.needs_hooks")),
            _ if busy => Some(t!("agent_switch.busy", agent = agent.label())),
            // Before its first prompt, or its hooks are not there to say it.
            _ if !said && to_chat => Some(t!("agent_switch.not_reported")),
            _ if !said => Some(t!("agent_switch.nothing_said")),
            _ => None,
        };
        Some(SwitchOffer {
            to,
            reason: reason.map(SharedString::from),
            under_way: connection.switches.is_under_way(pane),
        })
    }

    /// Has the conversation in `pane` go on as `to`.
    pub(super) fn switch_agent(
        &mut self,
        key: ConnectionKey,
        pane: PaneId,
        to: OpensAs,
        cx: &mut Context<Self>,
    ) {
        let request = AgentSwitch {
            pane,
            to_chat: to == OpensAs::Chat,
            end_others: false,
            by: BY,
        };
        self.begin_switch(key, request, cx);
    }

    fn begin_switch(&mut self, key: ConnectionKey, request: AgentSwitch, cx: &mut Context<Self>) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let running = connection.model.agents().get(&request.pane);
        let agent = running.map(|agent| agent.kind).or_else(|| {
            let chat = connection.session()?.pane(request.pane)?.chat()?;
            Some(chat.agent)
        });
        if connection
            .switches
            .begin(&mut connection.outbox, agent, request)
        {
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
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        match connection.switches.answered(id, request, outcome) {
            Answered::Stale => return,
            Answered::Shown => {}
            Answered::EndsOthers(others) => self.confirm_switch(key, request, others, cx),
            Answered::Refused(reason) => self.report_error(reason, cx),
        }
        cx.notify();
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
                let request = AgentSwitch {
                    end_others: true,
                    ..request
                };
                let switch = move |app: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                    app.begin_switch(key, request, cx);
                };
                confirm_danger(owner, confirm, switch, window, cx);
            });
        });
    }

    fn cancel_switch(&mut self, key: ConnectionKey, pane: PaneId, cx: &mut Context<Self>) {
        if let Some(connection) = self.connection_mut(key) {
            connection.switches.cancel(&connection.outbox, pane);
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
        let switch = connection.switches.panes.get(&pane)?;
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
            // Whether it goes or stays, its state says.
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
                    |app, key, pane, cx| app.switch_agent(key, pane, OpensAs::Chat, cx),
                ))
                .child(button(
                    "agent-switch-retry",
                    t!("chat.retry"),
                    |app, key, pane, cx| app.switch_agent(key, pane, OpensAs::Terminal, cx),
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
    offer: &SwitchOffer,
    can_mutate: bool,
) -> Button {
    let (owner, to, label) = (owner.clone(), offer.to, offer.label());
    Button::new(format!("pane-switch-{key}-{}", pane_id.as_u64()))
        .icon(to.icon())
        .xsmall()
        .ghost()
        .tab_stop(false)
        .tooltip(offer.reason.clone().unwrap_or_else(|| label.clone()))
        .accessibility_label(label)
        .debug_selector(move || format!("pane-switch-{}", pane_id.as_u64()))
        .loading(offer.under_way)
        .disabled(!can_mutate || offer.reason.is_some())
        .on_click(move |_, _, cx| {
            let _ = owner.update(cx, |app, cx| {
                app.set_target_pane(key, pane_id, cx);
                app.switch_agent(key, pane_id, to, cx);
            });
        })
}

pub(super) fn switch_item(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    pane_id: PaneId,
    offer: &SwitchOffer,
    can_mutate: bool,
) -> PopupMenuItem {
    let (owner, to) = (owner.clone(), offer.to);
    let item = item_with_reason(offer.label(), offer.reason.clone());
    let item = if can_mutate && !offer.under_way {
        item
    } else {
        item.disabled(true)
    };
    item.on_click(move |_, _, cx| {
        let _ = owner.update(cx, |app, cx| app.switch_agent(key, pane_id, to, cx));
    })
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the app module's glob brings in GPUI's `#[test]` macro.
    use super::{Answered, DeviceSwitches};
    use crate::app::chat::BY;
    use crate::app::outbox::Outbox;
    use condr_core::protocol::{
        AgentSwitch, AgentSwitchProgress, Call, ChatRequest, ClientMessage, Failure, Request, kind,
    };
    use condr_core::{AgentKind, PaneId};
    use std::collections::HashSet;

    fn to_terminal(pane: u64) -> AgentSwitch {
        AgentSwitch {
            pane: PaneId::from_u64(pane),
            to_chat: false,
            end_others: false,
            by: BY,
        }
    }

    fn failed() -> Result<AgentSwitchProgress, Failure> {
        Err(Failure::new(kind::SWITCH_FAILED, "codex: not found"))
    }

    #[test]
    fn a_switch_is_asked_for_and_only_its_own_answer_counts() {
        let (mut outbox, sent) = Outbox::connected();
        let mut switches = DeviceSwitches::default();
        let request = to_terminal(4);
        assert!(!switches.begin(&mut outbox, None, request), "of no Agent");
        assert!(switches.begin(&mut outbox, Some(AgentKind::Codex), request));
        let Ok(ClientMessage::Call(Call {
            id,
            request: Request::Chat(asked),
            ..
        })) = sent.try_recv()
        else {
            panic!("a Call");
        };
        assert_eq!(asked, ChatRequest::SwitchAgent(request));

        let done = || Ok(AgentSwitchProgress::Done);
        assert_eq!(switches.answered(id + 1, request, done()), Answered::Stale);
        assert!(switches.is_under_way(request.pane));
        assert_eq!(switches.answered(id, request, failed()), Answered::Shown);
        assert_eq!(switches.answered(id, request, done()), Answered::Stale);

        // Again, by the Agent it was about.
        assert!(switches.begin(&mut outbox, None, request));
        switches.cancel(&outbox, request.pane);
        assert!(!switches.is_under_way(request.pane));
        let last = sent.try_iter().last();
        assert!(
            matches!(last, Some(ClientMessage::Cancel { id: cancelled }) if cancelled == id + 1)
        );
    }

    #[test]
    fn a_failure_is_let_go_of_once_an_agent_runs_and_with_its_pane() {
        let (mut outbox, _sent) = Outbox::connected();
        let mut switches = DeviceSwitches::default();
        let mut fail = |switches: &mut DeviceSwitches, pane| {
            let request = to_terminal(pane);
            let id = outbox.next_request_id();
            assert!(switches.begin(&mut outbox, Some(AgentKind::Codex), request));
            switches.answered(id + 1, request, failed());
        };
        fail(&mut switches, 4);
        fail(&mut switches, 5);
        switches.agent_runs(PaneId::from_u64(4));
        assert!(!switches.panes.contains_key(&PaneId::from_u64(4)));
        assert!(switches.panes.contains_key(&PaneId::from_u64(5)));
        switches.retain(&HashSet::new());
        assert!(switches.panes.is_empty());

        // One under way has an Agent at both ends of it.
        let request = to_terminal(4);
        assert!(switches.begin(&mut outbox, Some(AgentKind::Codex), request));
        switches.agent_runs(request.pane);
        assert!(switches.is_under_way(request.pane));
    }
}
