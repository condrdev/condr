//! The Agent integrations page: how long an idle Agent of a Chat keeps running (ADR 0115),
//! the Condr Skill on the Device (ADR 0105), then each agent, whether it is on that machine
//! and its status hooks there (ADR 0014).

use super::*;
use crate::app::agents::AgentPurpose;
use crate::app::first_run::{external_link, skill_state_word};
use condr_core::agent_skill::{SkillAction, SkillReport, SkillState};
use condr_core::protocol::DEFAULT_CHAT_IDLE_MINUTES;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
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

/// How long the Agent of a Chat may be idle before its process ends (ADR 0115); `None` for a
/// Server that has no such setting.
fn chat_group(
    this: &SettingsView,
    settings: &Entity<SettingsView>,
    cx: &App,
) -> Option<SettingsGroup> {
    let now = this.selected_connection(cx, |c| c.model.settings().chat_idle_minutes)??;
    let mut choices = vec![30, 60, 180, 480];
    // One written into `config.toml` by hand.
    if now != 0 && !choices.contains(&now) {
        choices.push(now);
        choices.sort_unstable();
    }
    choices.push(0);
    let options = choices
        .into_iter()
        .map(|minutes| (minutes.to_string().into(), chat_idle_label(minutes).into()))
        .collect();
    let (get, set) = (settings.clone(), settings.clone());
    Some(
        SettingsGroup::new().title(message!("new_chat.chat")).item(
            SettingRow::dropdown(
                "chat-idle",
                message!("settings.agents.chat_idle"),
                options,
                move |cx| {
                    selected_connection(&get, cx, |c| c.model.settings().chat_idle_minutes)
                        .flatten()
                        .unwrap_or(DEFAULT_CHAT_IDLE_MINUTES)
                        .to_string()
                        .into()
                },
                move |minutes, cx| {
                    if let Ok(minutes) = minutes.parse() {
                        set_chat_idle(&set, minutes, cx);
                    }
                },
                Some("180"),
            )
            .description(message!("settings.agents.chat_idle_description")),
        ),
    )
}

fn chat_idle_label(minutes: u32) -> Cow<'static, str> {
    match (minutes / 60, minutes % 60) {
        (0, 0) => t!("settings.agents.chat_idle_never"),
        (1, 0) => t!("settings.agents.chat_idle_hours.one", count = 1),
        (hours, 0) => t!("settings.agents.chat_idle_hours.other", count = hours),
        (0, 1) => t!("settings.agents.chat_idle_minutes.one", count = 1),
        _ => t!("settings.agents.chat_idle_minutes.other", count = minutes),
    }
}

/// What choosing how long an Agent may be idle does; tests call it without the dropdown.
pub(in crate::app) fn set_chat_idle(settings: &Entity<SettingsView>, minutes: u32, cx: &mut App) {
    settings.update(cx, |this, cx| {
        let key = this.selected_device;
        let _ = this.owner.update(cx, |owner, _| {
            owner.set_server_setting(key, ServerSetting::ChatIdleMinutes(minutes))
        });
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
    let mut group = SettingsGroup::new()
        .title(message!("first_run.step.orchestration"))
        .description(message!("first_run.summary.orchestration"));
    if let Some(error) = error {
        group = group.item(lazy(move |_, cx| {
            div()
                .text_color(cx.theme().danger)
                .child(t!("settings.agents.skill_failed", error = error))
        }));
    }
    group.item(SettingRow::new(
        message!("settings.agents.skill"),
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

/// Every supported agent, those on the selected Server's machine first: whether it is
/// there, and the hooks action its state allows; the Server writes the agent's own
/// configuration (ADR 0014). Built on every render, so the rows follow the latest reports.
pub(in crate::app) fn agents_page(
    this: &SettingsView,
    settings: &Entity<SettingsView>,
    (reports, error): (Vec<HooksReport>, Option<String>),
    on_path: Option<Vec<AgentKind>>,
    skill: Option<(Option<SkillReport>, Option<String>)>,
    cx: &App,
) -> SettingsPage {
    let skill = skill.map(|skill| skill_group(settings, skill));
    let mut group = SettingsGroup::new()
        .title(message!("settings.agents.hooks"))
        .description(message!("settings.agents.hooks_description"));
    if let Some(error) = error {
        group = group.item(lazy(move |_, cx| {
            div()
                .text_color(cx.theme().danger)
                .child(t!("settings.agents.hooks_failed", error = error))
        }));
    }
    let found = |agent: AgentKind| on_path.as_ref().map(|on_path| on_path.contains(&agent));
    let mut agents = AgentKind::ALL;
    agents.sort_by_key(|agent| found(*agent) == Some(false));
    for agent in agents {
        let found = found(agent);
        let report = reports.iter().find(|report| report.agent == agent).cloned();
        let settings = settings.clone();
        // A custom row rather than `SettingRow::new`: the title carries the agent's
        // mark, which the standard title slot cannot.
        let row = lazy(move |_, cx| {
            h_flex()
                .w_full()
                .min_h(rems(2.))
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
                        .child(agent.label())
                        .when(agent.spec().program_status, |this| {
                            this.child(program_status_tag(agent))
                        }),
                )
                .child(agent_field(&settings, agent, found, report.as_ref(), cx))
        });
        group = group.named_item(agent.label(), row);
    }
    SettingsPage::new(t!("settings.agents.title"))
        .groups(chat_group(this, settings, cx))
        .groups(skill)
        .group(group)
}

/// Marks an agent that reports its own state (ADR 0044), whatever version is installed.
fn program_status_tag(agent: AgentKind) -> impl IntoElement {
    div()
        .id(format!("agent-program-status-{}", agent.id()))
        .debug_selector(move || format!("agent-program-status-{}", agent.id()))
        .flex_none()
        .child(Tag::secondary().xsmall().child("OSC 7501"))
        .tooltip(|window, cx| {
            Tooltip::new(SharedString::from(t!("settings.agents.program_status"))).build(window, cx)
        })
}

/// One row's field: whether the agent is on the machine, with its install page when it is
/// not, then its hooks, whose state the buttons alone say. Hooks can go in before the
/// agent does. A missing report disables them rather than guessing.
fn agent_field(
    settings: &Entity<SettingsView>,
    agent: AgentKind,
    found: Option<bool>,
    report: Option<&HooksReport>,
    cx: &App,
) -> AnyElement {
    let state = report.map(|report| report.state);
    let (word, color) = match found {
        Some(true) => (t!("settings.agents.found"), cx.theme().success),
        Some(false) => (
            t!("first_run.agents.not_found"),
            cx.theme().muted_foreground,
        ),
        None => (t!("settings.agents.checking"), cx.theme().muted_foreground),
    };
    let action = |id: &'static str, label: Cow<'static, str>, action: HooksAction| {
        let settings = settings.clone();
        let id = format!("agent-hooks-{}-{id}", agent.id());
        Button::new(id.clone())
            .debug_selector(move || id)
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
                .debug_selector(move || format!("agent-{}-found", agent.id()))
                .whitespace_nowrap()
                .text_color(color)
                .child(word),
        )
        .when(found == Some(false), |this| {
            this.child(external_link(
                format!("agent-install-guide-{}", agent.id()),
                t!("first_run.agents.install_guide"),
                agent.spec().install_url,
            ))
        })
        .when(
            !matches!(state, Some(HooksState::Installed | HooksState::Unsupported)),
            |this| {
                this.child(action(
                    "install",
                    if state == Some(HooksState::Outdated) {
                        t!("first_run.agents.update")
                    } else {
                        t!("first_run.agents.install")
                    },
                    HooksAction::Install,
                ))
            },
        )
        .when(
            matches!(state, Some(HooksState::Installed | HooksState::Outdated)),
            |this| {
                this.child(action(
                    "uninstall",
                    t!("settings.agents.uninstall_hooks"),
                    HooksAction::Uninstall,
                ))
            },
        )
        .into_any_element()
}
