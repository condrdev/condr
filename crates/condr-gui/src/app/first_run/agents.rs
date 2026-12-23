//! Step 2: the Agents on the local Device's PATH and their hooks, then the notification
//! the person meets macOS's permission prompt with (ADR 0105).

use super::super::agents::AgentPurpose;
use super::super::settings::SettingsGroup;
use super::*;
use condr_core::agent_hooks::{HooksAction, HooksReport, HooksState};

pub(super) fn render(owner: &WeakEntity<Condr>, condr: &Entity<Condr>, cx: &App) -> AnyElement {
    let this = condr.read(cx);
    let Some(key) = this.first_run.as_ref().map(|first_run| first_run.key) else {
        return div().into_any_element();
    };
    let connection = this.connection(key);
    let on_path = connection.and_then(|connection| connection.agents.on_path.clone());
    let reports = connection
        .map(|connection| connection.agents.hooks.clone())
        .unwrap_or_default();
    let error = connection.and_then(|connection| connection.agents.hooks_error.clone());
    let agents = match on_path {
        None => div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(t!("settings.agents.checking"))
            .into_any_element(),
        Some(found) if found.is_empty() => install_guides(cx),
        Some(found) => found_agents(owner, key, &found, &reports, error, cx),
    };
    let test_owner = owner.clone();
    v_flex()
        .w_full()
        .gap_6()
        .child(agents)
        .child(
            SettingsGroup::new().item(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_4()
                    .child(div().flex_1().child(t!("settings.notifications.title")))
                    .child(
                        Button::new("send-test-notification")
                            .debug_selector(|| "first-run-test-notification".into())
                            .label(t!("settings.notifications.test"))
                            .on_click(move |_, _, cx| {
                                let _ = test_owner
                                    .update(cx, |owner, cx| owner.send_test_notification(cx));
                            }),
                    ),
            ),
        )
        .into_any_element()
}

/// The title row's Install all hooks, while two or more found Agents wait for theirs.
pub(super) fn actions(
    owner: &WeakEntity<Condr>,
    condr: &Entity<Condr>,
    cx: &App,
) -> Option<AnyElement> {
    let this = condr.read(cx);
    let key = this.first_run.as_ref()?.key;
    let agents = &this.connection(key)?.agents;
    let waiting_agents: Vec<AgentKind> = agents
        .on_path
        .as_deref()?
        .iter()
        .copied()
        .filter(|kind| {
            waiting(
                agents
                    .hooks
                    .iter()
                    .find(|report| report.agent == *kind)
                    .map(|report| report.state),
            )
        })
        .collect();
    if waiting_agents.len() < 2 {
        return None;
    }
    let owner = owner.clone();
    Some(
        Button::new("first-run-install-all-hooks")
            .debug_selector(|| "first-run-install-all-hooks".into())
            .label(t!("first_run.agents.install_all"))
            .on_click(move |_, _, cx| {
                let _ = owner.update(cx, |this, cx| {
                    for agent in &waiting_agents {
                        this.set_agent_hooks(
                            key,
                            *agent,
                            HooksAction::Install,
                            AgentPurpose::Hooks,
                        );
                    }
                    cx.notify();
                });
            })
            .into_any_element(),
    )
}

/// What hooks still wait to be installed or brought up to date.
fn waiting(state: Option<HooksState>) -> bool {
    matches!(state, Some(HooksState::Missing | HooksState::Outdated))
}

fn found_agents(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    found: &[AgentKind],
    reports: &[HooksReport],
    error: Option<String>,
    cx: &App,
) -> AnyElement {
    let state = |kind: AgentKind| {
        reports
            .iter()
            .find(|report| report.agent == kind)
            .map(|report| report.state)
    };
    let missing: Vec<AgentKind> = AgentKind::ALL
        .into_iter()
        .filter(|kind| !found.contains(kind))
        .collect();
    let group =
        SettingsGroup::new()
            .items(found.iter().map(|kind| {
                agent_row(*kind, hooks_action(owner, key, *kind, state(*kind), cx), cx)
            }))
            .items((!missing.is_empty()).then(|| not_found(&missing, cx)));
    v_flex()
        .w_full()
        .gap_3()
        .children(error.map(|error| {
            div()
                .text_sm()
                .text_color(cx.theme().danger)
                .child(t!("settings.agents.hooks_failed", error = error))
        }))
        .child(group)
        .into_any_element()
}

/// The hooks' state where nothing is left to do, the button where something is.
fn hooks_action(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    kind: AgentKind,
    state: Option<HooksState>,
    cx: &App,
) -> AnyElement {
    let word = |text: Cow<'static, str>, color: Hsla| {
        div()
            .debug_selector(move || format!("first-run-hooks-{}-state", kind.id()))
            .whitespace_nowrap()
            .text_sm()
            .text_color(color)
            .child(text)
            .into_any_element()
    };
    match state {
        Some(HooksState::Installed) => word(t!("settings.agents.installed"), cx.theme().success),
        Some(HooksState::Unsupported) => word(
            t!("settings.agents.unsupported"),
            cx.theme().muted_foreground,
        ),
        None => word(t!("settings.agents.checking"), cx.theme().muted_foreground),
        Some(state @ (HooksState::Missing | HooksState::Outdated)) => {
            let owner = owner.clone();
            Button::new(SharedString::from(format!("first-run-hooks-{}", kind.id())))
                .debug_selector(move || format!("first-run-hooks-{}", kind.id()))
                .outline()
                .label(if state == HooksState::Outdated {
                    t!("first_run.agents.update")
                } else {
                    t!("first_run.agents.install")
                })
                .on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        this.set_agent_hooks(key, kind, HooksAction::Install, AgentPurpose::Hooks);
                        cx.notify();
                    });
                })
                .into_any_element()
        }
    }
}

pub(super) fn agent_row(kind: AgentKind, end: AnyElement, cx: &App) -> AnyElement {
    h_flex()
        .debug_selector(move || format!("first-run-agent-{}", kind.id()))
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
                .child(crate::widgets::icons::agent_mark(kind, cx.theme().foreground).small())
                .child(div().truncate().child(kind.label())),
        )
        .child(end)
        .into_any_element()
}

/// The supported Agents not on PATH as one row of their marks, each named on hover,
/// beside the full list.
fn not_found(missing: &[AgentKind], cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .debug_selector(|| "first-run-agents-not-found".into())
        .w_full()
        .items_center()
        .gap_4()
        .text_sm()
        .text_color(muted)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_3()
                .items_center()
                .overflow_hidden()
                .child(div().flex_none().child(t!("first_run.agents.not_found")))
                .children(missing.iter().map(|kind| {
                    let kind = *kind;
                    div()
                        .id(SharedString::from(format!(
                            "first-run-missing-{}",
                            kind.id()
                        )))
                        .flex_none()
                        .child(
                            crate::widgets::icons::agent_mark(kind, muted)
                                .small()
                                .text_color(muted),
                        )
                        .tooltip(move |window, cx| Tooltip::new(kind.label()).build(window, cx))
                })),
        )
        .child(external_link(
            "first-run-supported-agents",
            t!("first_run.agents.supported"),
            AGENTS_DOCS_URL,
        ))
        .into_any_element()
}

/// With no Agent found, every supported one with its own install page; the person can
/// still go on.
fn install_guides(cx: &App) -> AnyElement {
    SettingsGroup::new()
        .items(AgentKind::ALL.into_iter().map(|kind| {
            agent_row(
                kind,
                external_link(
                    SharedString::from(format!("first-run-install-{}", kind.id())),
                    t!("first_run.agents.install_guide"),
                    kind.spec().install_url,
                )
                .into_any_element(),
                cx,
            )
        }))
        .into_any_element()
}

/// A link button to a page outside Condr, which Settings' Agents share.
pub(in crate::app) fn external_link(
    id: impl Into<SharedString>,
    label: Cow<'static, str>,
    url: &'static str,
) -> impl IntoElement {
    let id = id.into();
    Button::new(id.clone())
        .debug_selector(move || id.to_string())
        .link()
        .label(label)
        .icon(Icon::new(IconName::ExternalLink).xsmall())
        .on_click(move |_, _, cx| cx.open_url(url))
}
