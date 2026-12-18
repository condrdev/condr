//! Step 4: the Condr Skill, which Condr writes itself into the folders the Agents on the
//! local Device's PATH read, under one button for all of them (ADR 0105).

use super::super::settings::SettingsGroup;
use super::agents::agent_row;
use super::*;
use condr_core::agent_skill::{SkillAction, SkillState};

pub(super) fn render(condr: &Entity<Condr>, cx: &App) -> AnyElement {
    let this = condr.read(cx);
    let Some(key) = this.first_run.as_ref().map(|first_run| first_run.key) else {
        return div().into_any_element();
    };
    let Some(agents) = this.connection(key).map(|connection| &connection.agents) else {
        return div().into_any_element();
    };
    // A Server that predates the Skill: nothing here would work.
    if agents.skill_unsupported {
        return div().into_any_element();
    }
    let Some(report) = agents.skill.as_ref() else {
        return div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(t!("settings.agents.checking"))
            .into_any_element();
    };
    let rows = report.agents.iter().map(|agent| {
        let kind = agent.agent;
        let (word, color) = state_word(agent.state, cx);
        agent_row(
            kind,
            div()
                .debug_selector(move || format!("first-run-skill-{}-state", kind.id()))
                .whitespace_nowrap()
                .text_sm()
                .text_color(color)
                .child(word)
                .into_any_element(),
            cx,
        )
    });
    v_flex()
        .w_full()
        .gap_3()
        .children(agents.skill_error.clone().map(|error| {
            div()
                .text_sm()
                .text_color(cx.theme().danger)
                .child(t!("settings.agents.skill_failed", error = error))
        }))
        .when(!report.agents.is_empty(), |this| {
            this.child(SettingsGroup::new().items(rows))
        })
        .into_any_element()
}

/// The title row's one button: Install Skill, Update Skill, or Installed with nothing to
/// do; shown with no Agent found too, for the shared folder.
pub(super) fn actions(
    owner: &WeakEntity<Condr>,
    condr: &Entity<Condr>,
    cx: &App,
) -> Option<AnyElement> {
    let this = condr.read(cx);
    let key = this.first_run.as_ref()?.key;
    let agents = &this.connection(key)?.agents;
    if agents.skill_unsupported {
        return None;
    }
    let report = agents.skill.as_ref()?;
    let owner = owner.clone();
    Some(
        Button::new("first-run-skill")
            .debug_selector(|| "first-run-skill".into())
            .map(|button| match report.state {
                SkillState::Missing => button.label(t!("first_run.skill.install")),
                SkillState::Outdated => button.label(t!("first_run.skill.update")),
                SkillState::Installed => button
                    .icon(IconName::Check)
                    .label(t!("settings.agents.installed"))
                    .disabled(true),
            })
            .on_click(move |_, _, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.request_agent_skill(key, SkillAction::Install);
                    cx.notify();
                });
            })
            .into_any_element(),
    )
}

/// The Skill's state in one folder, as Settings words it.
pub(in crate::app) fn state_word(state: SkillState, cx: &App) -> (Cow<'static, str>, Hsla) {
    match state {
        SkillState::Installed => (t!("settings.agents.installed"), cx.theme().success),
        SkillState::Outdated => (t!("settings.agents.outdated"), cx.theme().warning),
        SkillState::Missing => (t!("settings.agents.missing"), cx.theme().muted_foreground),
    }
}
