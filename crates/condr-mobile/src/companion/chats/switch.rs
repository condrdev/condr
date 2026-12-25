//! Moving a Pane's conversation between a terminal and a Chat (ADR 0115).

use super::*;
use condr_core::{AgentState, ChatInterface};

/// How far a switch is.
#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum SwitchStep {
    Ending,
    /// The old side's CLI still holds the conversation, for up to 90 seconds.
    Waiting,
    Starting,
}

impl Device {
    /// Whether the terminal's conversation can go on in a Chat now: its Agent has reported
    /// one, and neither works nor waits.
    pub(in crate::companion) fn becomes_chat(&self, pane: PaneId) -> bool {
        self.takes_chats
            && self.model.agents().get(&pane).is_some_and(|agent| {
                matches!(agent.kind.spec().chat, ChatInterface::Protocol(chat) if chat.switches)
                    && agent.session_id.is_some()
                    && matches!(agent.state, AgentState::Idle | AgentState::Done)
            })
    }

    /// Takes in how far a switch is; false once it is over, when the answer is for the one
    /// who waits.
    pub(in crate::companion) fn switching(&mut self, answer: &Answer) -> bool {
        let Answer::SwitchAgent {
            id,
            request,
            outcome,
        } = answer
        else {
            return false;
        };
        // One given up, or the watch's own end after its last step.
        if !self.waiting.contains_key(id) {
            return true;
        }
        let step = match outcome {
            Ok(AgentSwitchProgress::Ending) => SwitchStep::Ending,
            Ok(AgentSwitchProgress::Waiting) => SwitchStep::Waiting,
            Ok(AgentSwitchProgress::Starting) => SwitchStep::Starting,
            Ok(AgentSwitchProgress::Done) | Err(_) => {
                self.switches.remove(&request.pane);
                return false;
            }
        };
        self.switches.insert(request.pane, (*id, step));
        true
    }
}

#[uniffi::export]
impl Companion {
    /// Moves the Pane's conversation into a Chat, or into a terminal, keeping the Pane.
    /// It returns once that is done, and [`PaneView::switching`] says how far it is.
    /// `end_others` ends what else the terminal's shell runs, which the person has seen
    /// ([`MobileError::OtherProcesses`]).
    pub fn switch_agent(
        &self,
        address: String,
        pane: u64,
        to_chat: bool,
        end_others: bool,
    ) -> Result<(), MobileError> {
        ask!(
            self.shared,
            &address,
            Ask::SwitchAgent(AgentSwitch {
                pane: PaneId::from_u64(pane),
                to_chat,
                end_others,
                by: BY,
            })
        )
        .map(drop)
    }

    /// Stops a switch where that still leaves the Pane as it was; the one who waits for it
    /// gets [`MobileError::Interrupted`].
    pub fn cancel_switch(&self, address: String, pane: u64) {
        let mut state = self.shared.lock();
        if let Some(device) = state.devices.get_mut(&address)
            && let Some((id, _)) = device.switches.remove(&PaneId::from_u64(pane))
        {
            device.send(ClientMessage::Cancel { id });
            device.waiting.remove(&id);
            state.mark_device(&address);
        }
        drop(state);
        self.shared.wake.notify_one();
    }
}
