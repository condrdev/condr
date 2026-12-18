//! The Agent integrations page: the Condr Skill on the Device (ADR 0105), then each agent's
//! status hooks there (ADR 0014).

use super::*;
use crate::app::agents::AgentPurpose;
use crate::app::first_run::skill_state_word;
use condr_core::agent_skill::{SkillAction, SkillReport, SkillState};
use rust_i18n::t;
use std::borrow::Cow;

/// What one hooks action does: asks the selected Server and lets the reply repaint.
pub(in crate::app) fn run_agent_hooks(
    settings: &Entity<SettingsView>,
    agent: AgentKind,
    action: HooksAction,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| {
        let key = this.selected_device;
        let _ = this.owner.update(cx, |owner, _| {
            owner.set_agent_hooks(key, agent, action, AgentPurpose::Hooks)
        });
        cx.notify();
    });
}

/// What one Skill action does: asks the selected Server and lets the reply repaint.
fn run_agent_skill(settings: &Entity<SettingsView>, action: SkillAction, cx: &mut App) {
    settings.update(cx, |this, cx| {
        let key = this.selected_device;
        let _ = this
            .owner
            .update(cx, |owner, _| owner.request_agent_skill(key, action));
        cx.notify();
    });
}

/// The Condr Skill on the selected Server's machine, with the actions its state allows;
/// `None` for a Server that refused to say, which hides it (ADR 0105).
fn skill_group(
    settings: &Entity<SettingsView>,
    (report, error): (Option<SkillReport>, Option<String>),
) -> SettingsGroup {
    let state = report.map(|report| report.state);
    let settings = settings.clone();
    let mut group = SettingsGroup::new();
    if let Some(error) = error {
        group = group.item(lazy(move |_, cx| {
            div()
                .text_color(cx.theme().danger)
                .child(t!("settings.agents.skill_failed", error = error))
        }));
    }
    group.item(SettingRow::new(
        t!("settings.agents.skill"),
        move |_, cx| {
            let (word, color) = match state {
                Some(state) => skill_state_word(state, cx),
                None => (t!("settings.agents.checking"), cx.theme().muted_foreground),
            };
            let action = |id: &'static str, label: Cow<'static, str>, action: SkillAction| {
                let settings = settings.clone();
                Button::new(format!("condr-skill-{id}"))
                    .label(label)
                    .outline()
                    .disabled(state.is_none())
                    .on_click(move |_, _, cx| run_agent_skill(&settings, action, cx))
            };
            h_flex()
                .flex_none()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .debug_selector(|| "condr-skill-state".into())
                        .whitespace_nowrap()
                        .text_color(color)
                        .child(word),
                )
                .when(state != Some(SkillState::Installed), |this| {
                    this.child(action(
                        "install",
                        if state == Some(SkillState::Outdated) {
                            t!("settings.agents.update")
                        } else {
                            t!("settings.agents.install")
                        },
                        SkillAction::Install,
                    ))
                })
                .when(
                    matches!(state, Some(SkillState::Installed | SkillState::Outdated)),
                    |this| {
                        this.child(action(
                            "uninstall",
                            t!("settings.agents.uninstall"),
                            SkillAction::Uninstall,
                        ))
                    },
                )
        },
    ))
}

/// The status hooks of every supported agent on the selected Server's machine, with the
/// actions their state allows; the Server writes the agent's own configuration (ADR 0014).
/// Built on every render, so the rows follow the latest reports.
pub(in crate::app) fn agents_page(
    settings: &Entity<SettingsView>,
    (reports, error): (Vec<HooksReport>, Option<String>),
    skill: Option<(Option<SkillReport>, Option<String>)>,
) -> SettingsPage {
    let skill = skill.map(|skill| skill_group(settings, skill));
    let mut group = SettingsGroup::new();
    if let Some(error) = error {
        group = group.item(lazy(move |_, cx| {
            div()
                .text_color(cx.theme().danger)
                .child(t!("settings.agents.hooks_failed", error = error))
        }));
    }
    for agent in AgentKind::ALL {
        let report = reports.iter().find(|report| report.agent == agent).cloned();
        let settings = settings.clone();
        // A custom row rather than `SettingRow::new`: the title carries the agent's
        // mark, which the standard title slot cannot.
        group = group.item(lazy(move |_, cx| {
            h_flex()
                .w_full()
                .items_center()
                .gap_4()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .child(
                            crate::widgets::icons::agent_mark(agent, cx.theme().foreground).small(),
                        )
                        .child(agent.label()),
                )
                .child(agent_hooks_field(&settings, agent, report.as_ref(), cx))
        }));
    }
    SettingsPage::new(t!("settings.agents.title")).groups(skill.into_iter().chain([group]))
}

/// One row's field: the state as a word, then the one or two actions that change it.
/// Installed hooks only offer Uninstall; an outdated set offers Update beside it. A
/// missing report disables everything rather than guessing.
pub(in crate::app) fn agent_hooks_field(
    settings: &Entity<SettingsView>,
    agent: AgentKind,
    report: Option<&HooksReport>,
    cx: &App,
) -> AnyElement {
    let state = report.map(|report| report.state);
    let (state_label, color) = match state {
        Some(HooksState::Installed) => (t!("settings.agents.installed"), cx.theme().success),
        Some(HooksState::Outdated) => (t!("settings.agents.outdated"), cx.theme().warning),
        Some(HooksState::Missing) => (t!("settings.agents.missing"), cx.theme().muted_foreground),
        Some(HooksState::Unsupported) => (
            t!("settings.agents.unsupported"),
            cx.theme().muted_foreground,
        ),
        None => (t!("settings.agents.checking"), cx.theme().muted_foreground),
    };
    let install_label = if state == Some(HooksState::Outdated) {
        t!("settings.agents.update")
    } else {
        t!("settings.agents.install")
    };
    let action = |id: &'static str, label: Cow<'static, str>, action: HooksAction| {
        let settings = settings.clone();
        Button::new(format!("agent-hooks-{}-{id}", agent.id()))
            .label(label)
            .outline()
            .disabled(report.is_none())
            .on_click(move |_, _, cx| run_agent_hooks(&settings, agent, action, cx))
    };
    h_flex()
        .flex_none()
        .gap_2()
        .items_center()
        .child(
            div()
                .debug_selector(move || format!("agent-hooks-{}-state", agent.id()))
                .whitespace_nowrap()
                .text_color(color)
                .child(state_label),
        )
        .when(
            !matches!(state, Some(HooksState::Installed | HooksState::Unsupported)),
            |this| this.child(action("install", install_label, HooksAction::Install)),
        )
        .when(
            matches!(state, Some(HooksState::Installed | HooksState::Outdated)),
            |this| {
                this.child(action(
                    "uninstall",
                    t!("settings.agents.uninstall"),
                    HooksAction::Uninstall,
                ))
            },
        )
        .into_any_element()
}
