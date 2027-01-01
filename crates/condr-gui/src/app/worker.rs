//! What is at work in a Pane, as the sidebar, Search, Tasks and the notifications name it: an
//! Agent, or a Team in its group chat, which every Client is told of as one Agent (ADR 0120).

use super::chat::group::at_work;
use crate::widgets::icons::agent_mark;
use condr_client::SessionModel;
use condr_core::group::NAMES_APART;
use condr_core::{AgentKind, AgentSnapshot, AgentState, PaneId};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::Icon;
use gpui_kit::{Hsla, Styled as _};
use rust_i18n::t;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Worker {
    Agent(AgentKind),
    Team(String),
}

impl Worker {
    /// What `agent`, told of in `pane`, stands for.
    pub(super) fn in_pane(model: &SessionModel, pane: PaneId, agent: AgentKind) -> Self {
        match model.team(pane) {
            Some(team) => Self::Team(team.to_owned()),
            None => Self::Agent(agent),
        }
    }

    pub(super) fn name(&self) -> &str {
        match self {
            Self::Agent(agent) => agent.label(),
            Self::Team(team) => team,
        }
    }

    pub(super) fn mark(&self, color: Hsla) -> Icon {
        match self {
            Self::Agent(agent) => agent_mark(*agent, color),
            Self::Team(_) => Icon::new(Glyph::UserRoundGroup).text_color(color),
        }
    }

    /// What `snapshot` says it waits for or why it halted (ADR 0024). A group chat says who
    /// works, and one in which nobody asks anything waits because it is paused.
    pub(super) fn detail(&self, snapshot: &AgentSnapshot) -> Option<String> {
        let detail = snapshot.detail.clone();
        match (self, snapshot.state) {
            (Self::Team(_), AgentState::Working) => {
                let names = detail.iter().flat_map(|names| names.split(NAMES_APART));
                at_work(&names.map(str::to_owned).collect::<Vec<_>>())
            }
            (Self::Team(_), AgentState::Blocked) => {
                detail.or_else(|| Some(t!("group.paused.short").into_owned()))
            }
            _ => detail,
        }
    }
}
