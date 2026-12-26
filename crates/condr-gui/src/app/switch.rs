//! Switching a Pane nobody has used yet to a new terminal or a new Chat in its place
//! (ADR 0115), for who opened the one and wanted the other: the header's button and the
//! menu's item. A conversation that goes on in the Pane's other form is a Handover,
//! `handover`'s.

use super::new_chat::OpensAs;
use super::*;
use condr_core::protocol::{ChatPlace, Failure, LayoutApplied};
use rust_i18n::t;

/// The new shells this Client asked a Device for, while nobody has used them. What others
/// type there shows once it runs.
#[derive(Default)]
pub(super) struct DeviceSwitches {
    /// The commands whose answer names one.
    asked: HashSet<u64>,
    /// `true` for a Pane whose switch, either way, is under way.
    unused: HashMap<PaneId, bool>,
}

/// Whether `command` opens a shell for the person, and not for something Condr types into it.
pub(super) fn opens_shell(command: &LayoutCommand) -> bool {
    matches!(
        command,
        LayoutCommand::CreateTab { .. }
            | LayoutCommand::SplitPane { .. }
            | LayoutCommand::CreateWorkspace { .. }
            | LayoutCommand::CreateWorkspaceDirectory {
                clone_url: None,
                ..
            }
            | LayoutCommand::OpenWorktree { .. }
    )
}

impl DeviceSwitches {
    pub(super) fn asked(&mut self, request: u64) {
        self.asked.insert(request);
    }

    pub(super) fn layout_answered(
        &mut self,
        request: u64,
        outcome: &Result<LayoutApplied, Failure>,
    ) {
        if self.asked.remove(&request)
            && let Ok(applied) = outcome
            && let LayoutResult::WorkspaceCreated { pane_id, .. }
            | LayoutResult::TabCreated { pane_id, .. }
            | LayoutResult::PaneCreated { pane_id } = applied.result
        {
            self.unused.insert(pane_id, false);
        }
    }

    /// Someone typed into the Pane, or something runs there.
    pub(super) fn used(&mut self, pane: PaneId) {
        self.unused.remove(&pane);
    }

    pub(super) fn begins(&mut self, pane: PaneId) {
        self.unused.insert(pane, true);
    }

    /// The Pane's switch is over, and it `is_shell` or not. One nobody asked for here is
    /// none of this Client's.
    pub(super) fn over(&mut self, pane: PaneId, is_shell: bool) {
        if !is_shell {
            self.unused.remove(&pane);
        } else if let Some(under_way) = self.unused.get_mut(&pane) {
            *under_way = false;
        }
    }

    /// Lets go of the Panes that closed.
    pub(super) fn retain(&mut self, open: &HashSet<PaneId>) {
        self.unused.retain(|pane, _| open.contains(pane));
    }

    pub(super) fn connection_closed(&mut self) {
        *self = Self::default();
    }
}

/// What a Pane can be switched to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SwitchOffer {
    pub(super) to: OpensAs,
    pub(super) under_way: bool,
}

impl SwitchOffer {
    fn label(self) -> SharedString {
        match self.to {
            OpensAs::Chat => t!("switch.to_chat").into(),
            OpensAs::Terminal => t!("switch.to_terminal").into(),
        }
    }
}

impl Condr {
    /// `None` for a Pane somebody has used, or on a Device that can have no Chat.
    pub(super) fn switch_offer(&self, key: ConnectionKey, pane: PaneId) -> Option<SwitchOffer> {
        let connection = self.connection(key)?;
        let content = connection.session()?.pane(pane)?;
        if let Some(chat) = content.chat() {
            return connection.chat_unused(pane, chat).then(|| SwitchOffer {
                to: OpensAs::Terminal,
                under_way: connection.handovers.is_under_way(pane),
            });
        }
        let under_way = *connection.switches.unused.get(&pane)?;
        let is_shell = content.is_terminal()
            && !connection.model.agents().contains_key(&pane)
            && !connection.model.exited().contains(&pane);
        (is_shell && self.new_chat_agent(key).is_ok()).then_some(SwitchOffer {
            to: OpensAs::Chat,
            under_way,
        })
    }

    fn switch(&mut self, key: ConnectionKey, pane: PaneId, to: OpensAs, cx: &mut Context<Self>) {
        match to {
            OpensAs::Chat => self.open_chat(key, ChatPlace::InsteadOf(pane)),
            OpensAs::Terminal => {
                if let Some(connection) = self.connection_mut(key) {
                    connection.switches.begins(pane);
                }
                self.hand_over(key, pane, to, cx);
            }
        }
        cx.notify();
    }
}

/// The header's button, at the same place on both sides.
pub(super) fn switch_button(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    pane_id: PaneId,
    offer: SwitchOffer,
    can_mutate: bool,
) -> Button {
    let owner = owner.clone();
    Button::new(format!("pane-switch-{key}-{}", pane_id.as_u64()))
        .icon(offer.to.icon())
        .xsmall()
        .ghost()
        .tab_stop(false)
        .tooltip(offer.label())
        .accessibility_label(offer.label())
        .debug_selector(move || format!("pane-switch-{}", pane_id.as_u64()))
        .loading(offer.under_way)
        .disabled(!can_mutate)
        .on_click(move |_, _, cx| {
            let _ = owner.update(cx, |app, cx| {
                app.set_target_pane(key, pane_id, cx);
                app.switch(key, pane_id, offer.to, cx);
            });
        })
}

pub(super) fn switch_item(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    pane_id: PaneId,
    offer: SwitchOffer,
    can_mutate: bool,
) -> PopupMenuItem {
    let owner = owner.clone();
    PopupMenuItem::new(offer.label())
        .disabled(!can_mutate || offer.under_way)
        .on_click(move |_, _, cx| {
            let _ = owner.update(cx, |app, cx| app.switch(key, pane_id, offer.to, cx));
        })
}
