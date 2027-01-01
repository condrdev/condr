//! The menu that chooses an Agent, in an empty Chat and for a Team's Role (ADR 0115, ADR 0120).

use super::icons::agent_mark;
use condr_core::AgentKind;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use rust_i18n::t;
use std::rc::Rc;

/// `agents`, each with whether the Device has it. Those it lacks are a step further in, only
/// to be seen.
pub(crate) fn agent_menu(
    menu: PopupMenu,
    agents: &[(AgentKind, bool)],
    current: AgentKind,
    choose: impl Fn(AgentKind, &mut App) + 'static,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let item = move |agent: AgentKind, cx: &App| {
        PopupMenuItem::new(agent.label())
            .icon(agent_mark(agent, cx.theme().muted_foreground))
            .checked(agent == current)
    };
    let (installed, missing): (Vec<_>, Vec<_>) = agents
        .iter()
        .copied()
        .partition(|(_, installed)| *installed);
    let choose = Rc::new(choose);
    let menu = installed.into_iter().fold(menu, |menu, (agent, _)| {
        let choose = choose.clone();
        menu.item(item(agent, cx).on_click(move |_, _, cx| choose(agent, cx)))
    });
    if missing.is_empty() {
        return menu;
    }
    let title = t!("chat.picker.unavailable");
    menu.separator()
        .submenu(title, window, cx, move |menu, _, cx| {
            missing.iter().fold(menu, |menu, &(agent, _)| {
                menu.item(item(agent, cx).disabled(true))
            })
        })
}
