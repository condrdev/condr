//! The Team log viewer Pane (ADR 0082): the Workspace's current or last Team run read as a
//! group chat. Its Team and Members on top, a chip each that goes to its Pane; then every
//! message under its sender, its recipient an @ at its start and its delivery a mark by
//! its time, newest at the bottom, a long one folded; the run's start, end and Members
//! coming and going as quiet lines between.

use super::experts::TeamAvatar;
use super::left_sidebar::agent_sidebar_status;
use super::*;
use condr_core::{
    AgentDisplayState, DeliveryState, MemberStatus, TeamLogEntry, TeamLogEvent, TeamMessage,
    TeamRunStatus,
};
use rust_i18n::t;

/// What the Team log viewers keep between frames, by Device and Workspace.
#[derive(Default)]
pub(in crate::app) struct TeamLogState {
    /// The messages unfolded past their first lines.
    pub(in crate::app) unfolded: HashSet<(ConnectionKey, WorkspaceId, u64)>,
    /// Each Team log's scroll, which follows new messages while it is at the bottom.
    pub(in crate::app) scroll: HashMap<(ConnectionKey, WorkspaceId), ScrollHandle>,
}

/// A message shows this many lines until unfolded.
const FOLDED_LINES: usize = 6;

/// The sender's mark: the indent a message's text keeps under its name.
const SENDER_MARK: Rems = rems(1.25);

/// `HH:MM` in local time.
fn clock(at: u64) -> String {
    i64::try_from(at)
        .ok()
        .and_then(|at| jiff::Timestamp::from_millisecond(at).ok())
        .map(|at| {
            at.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// The sender of whatever came from outside any Pane, the GUI's Start among them (ADR 0082).
const USER: &str = "user";

/// How a sender reads: a Member's name as is, a Pane in words, the user as "You".
fn sender(from: &str) -> String {
    if from == USER {
        t!("team_log.you").into_owned()
    } else if let Some(pane) = from.strip_prefix("pane-") {
        t!("team_log.pane", pane = pane).into_owned()
    } else {
        from.to_owned()
    }
}

/// A quiet line across the log for the run's start and end.
fn divider(text: String, cx: &App) -> AnyElement {
    let rule = || div().flex_1().h_px().bg(cx.theme().border);
    h_flex()
        .gap_2()
        .items_center()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(rule())
        .child(text)
        .child(rule())
        .into_any_element()
}

/// What a message's deliveries come to: the worst state, and how many arrived of how many.
fn delivery_mark(message: &TeamMessage, cx: &App) -> Option<(Icon, Option<String>)> {
    let total = message.deliveries.len();
    if total == 0 {
        return None;
    }
    let states = || message.deliveries.iter().map(|delivery| delivery.state);
    let delivered = states()
        .filter(|state| matches!(state, DeliveryState::Delivered { .. }))
        .count();
    let theme = cx.theme();
    let icon = if states().any(|state| state == DeliveryState::Undelivered) {
        Icon::new(Glyph::TriangleAlert).text_color(theme.danger)
    } else if delivered < total {
        Icon::new(Glyph::Clock).text_color(theme.muted_foreground)
    } else {
        Icon::new(Glyph::Check).text_color(theme.muted_foreground)
    };
    let count = (total > 1).then(|| format!("{delivered}/{total}"));
    Some((icon.size_3p5(), count))
}

impl Condr {
    pub(in crate::app) fn render_team_log(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let log = self
            .connection(key)
            .and_then(|connection| connection.device_teams.logs.get(&workspace_id));
        let Some((run, entries)) =
            log.and_then(|log| log.run.as_ref().map(|run| (run, &log.entries)))
        else {
            return div()
                .debug_selector(|| "team-log-empty".into())
                .size_full()
                .p_4()
                .text_sm()
                .text_color(muted)
                .child(t!("team_log.no_run"))
                .into_any_element();
        };
        let started = entries
            .iter()
            .find(|entry| matches!(entry.event, TeamLogEvent::Started { .. }))
            .map(|entry| clock(entry.at));
        let status = if run.ended {
            t!("team_log.ended")
        } else {
            t!("team_log.running")
        };
        let heading = h_flex()
            .gap_2()
            .items_center()
            .child(TeamAvatar::Team(&run.team).render(false, cx))
            .child(
                v_flex()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_sm()
                            .font_semibold()
                            .child(run.team.clone()),
                    )
                    .child(
                        div()
                            .when(run.ended, |this| {
                                this.debug_selector(|| "team-log-ended".into())
                            })
                            .text_xs()
                            .text_color(muted)
                            .child(match started {
                                Some(time) => {
                                    format!("{status} · {}", t!("team_log.started_at", time = time))
                                }
                                None => status.into_owned(),
                            }),
                    ),
            );
        let members = h_flex().flex_wrap().gap_1p5().children(
            run.members
                .iter()
                .map(|member| self.team_member_chip(key, member, cx)),
        );
        let messages = v_flex().gap_4().children(
            entries
                .iter()
                .map(|entry| self.team_log_entry(key, workspace_id, run, entry, cx)),
        );
        // The heading and members stay put; only the messages scroll.
        v_flex()
            .debug_selector(|| "team-log".into())
            .size_full()
            .child(
                v_flex()
                    .flex_none()
                    .gap_3()
                    .p_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(heading)
                    .child(members),
            )
            .child(
                div()
                    .id(("team-log", workspace_id.as_u64()))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when_some(
                        self.team_log.scroll.get(&(key, workspace_id)),
                        |this, scroll| this.track_scroll(scroll),
                    )
                    .p_3()
                    .child(messages),
            )
            .into_any_element()
    }

    /// A Member as a chip: its Agent, name and state, a crown on the Leader and a count of
    /// what waits for it; its Role and state in words on hover, and a click goes to its Pane.
    fn team_member_chip(
        &self,
        key: ConnectionKey,
        member: &MemberStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let status = agent_sidebar_status(AgentDisplayState::of(member.state, true));
        let mut tooltip = format!(
            "{} · {} · {}",
            member.role,
            member.agent.label(),
            status.label
        );
        if member.queued > 0 {
            let waiting = if member.queued == 1 {
                t!("team_log.waiting.one", count = member.queued)
            } else {
                t!("team_log.waiting.other", count = member.queued)
            };
            tooltip = format!("{tooltip}\n{waiting}");
        }
        let owner = cx.weak_entity();
        let pane = member.pane;
        let hover = theme.list_hover;
        h_flex()
            .id(SharedString::from(format!(
                "team-log-member-{}",
                member.name
            )))
            .debug_selector(|| format!("team-log-member-{}", member.name))
            .gap_1()
            .items_center()
            .px_2()
            .py_0p5()
            .rounded_full()
            .border_1()
            .border_color(theme.border)
            .cursor_pointer()
            .hover(move |this| this.bg(hover))
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.select_pane(key, pane, window, cx);
                });
            })
            .text_xs()
            .child(crate::widgets::icons::agent_mark(member.agent, muted).size_3p5())
            .child(div().font_medium().child(member.name.clone()))
            .when(member.leader, |this| {
                this.child(Icon::new(Glyph::Crown).size_3().text_color(muted))
            })
            .child(div().size_1p5().rounded_full().bg(status.tone.color(cx)))
            .when(member.queued > 0, |this| {
                this.child(
                    div()
                        .px_1()
                        .rounded_full()
                        .bg(theme.secondary)
                        .text_color(theme.secondary_foreground)
                        .child(member.queued.to_string()),
                )
            })
            .into_any_element()
    }

    fn team_log_entry(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        run: &TeamRunStatus,
        entry: &TeamLogEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let time = clock(entry.at);
        let line = |text: String| {
            h_flex()
                .gap_2()
                .text_xs()
                .text_color(muted)
                .child(div().min_w_0().child(text))
                .child(time.clone())
                .into_any_element()
        };
        match &entry.event {
            TeamLogEvent::Started { team } => divider(
                format!("{} · {time}", t!("team_log.started", team = team)),
                cx,
            ),
            // A member is named after its Role ("review-1"), so the line names only its Agent.
            TeamLogEvent::Joined { member, .. } => {
                let agent = run
                    .members
                    .iter()
                    .find(|status| &status.name == member)
                    .map(|status| status.agent.label());
                line(
                    match agent {
                        Some(agent) => t!("team_log.joined", member = member, agent = agent),
                        None => t!("team_log.joined_bare", member = member),
                    }
                    .into_owned(),
                )
            }
            TeamLogEvent::Left { member } => line(t!("team_log.left", member = member).into()),
            TeamLogEvent::Ended => divider(format!("{} · {time}", t!("team_log.ended_at")), cx),
            TeamLogEvent::Message(message) => {
                self.team_message(key, workspace_id, run, entry, message, cx)
            }
        }
    }

    /// A message under its sender: an @ for whom it was sent to, as the sender wrote it, and
    /// its time after the name with a mark for how its delivery went, each recipient's on hover. The
    /// user's own has a line down its side.
    fn team_message(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        run: &TeamRunStatus,
        entry: &TeamLogEntry,
        message: &TeamMessage,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let unfolded = self
            .team_log
            .unfolded
            .contains(&(key, workspace_id, entry.id));
        let lines = message.text.lines().count();
        let text = if unfolded || lines <= FOLDED_LINES {
            message.text.clone()
        } else {
            message
                .text
                .lines()
                .take(FOLDED_LINES)
                .collect::<Vec<_>>()
                .join("\n")
        };
        let mention = format!("@{}", message.to);
        let body = StyledText::new(format!("{mention} {text}")).with_highlights([(
            0..mention.len(),
            HighlightStyle {
                color: Some(theme.link),
                font_weight: Some(FontWeight::MEDIUM),
                ..HighlightStyle::default()
            },
        )]);
        let owner = cx.weak_entity();
        let fold = (lines > FOLDED_LINES).then(|| {
            div()
                .id(("team-log-fold", entry.id))
                .debug_selector(move || format!("team-log-fold-{}", entry.id))
                .text_xs()
                .text_color(theme.link)
                .cursor_pointer()
                .child(if unfolded {
                    t!("team_log.fold").into_owned()
                } else {
                    t!("team_log.unfold", count = lines - FOLDED_LINES).into_owned()
                })
                .on_click({
                    let id = entry.id;
                    move |_, _, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            let item = (key, workspace_id, id);
                            if !this.team_log.unfolded.remove(&item) {
                                this.team_log.unfolded.insert(item);
                            }
                            cx.notify();
                        });
                    }
                })
        });
        let from = run
            .members
            .iter()
            .find(|member| member.name == message.from);
        let known = !message.from.is_empty();
        let mark = match from {
            Some(member) => crate::widgets::icons::agent_mark(member.agent, muted)
                .size_4()
                .into_any_element(),
            None => Icon::new(if message.from.starts_with("pane-") {
                Glyph::SquareTerminal
            } else {
                Glyph::UserRound
            })
            .size_4()
            .text_color(muted)
            .into_any_element(),
        };
        let delivery = delivery_mark(message, cx).map(|(icon, count)| {
            let recipients = message
                .deliveries
                .iter()
                .map(|delivery| {
                    let state = match delivery.state {
                        DeliveryState::Waiting => t!("team_log.delivery.waiting").into_owned(),
                        DeliveryState::Delivered { at } => {
                            format!("{} {}", t!("team_log.delivery.delivered"), clock(at))
                        }
                        DeliveryState::Undelivered => {
                            t!("team_log.delivery.undelivered").into_owned()
                        }
                    };
                    format!("{} · {state}", delivery.recipient)
                })
                .collect::<Vec<_>>()
                .join("\n");
            h_flex()
                .id(("team-log-delivery", entry.id))
                .debug_selector(move || format!("team-log-delivery-{}", entry.id))
                .gap_0p5()
                .items_center()
                .child(icon)
                .children(count)
                .tooltip(move |window, cx| Tooltip::new(recipients.clone()).build(window, cx))
        });
        let yours = message.from == USER;
        v_flex()
            .debug_selector(move || format!("team-log-message-{}", entry.id))
            .gap_1()
            .when(yours, |this| {
                this.border_l_2().border_color(theme.primary).pl_2()
            })
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .w(SENDER_MARK)
                            .flex_none()
                            .flex()
                            .justify_center()
                            .when(known, |this| this.child(mark)),
                    )
                    .when(known, |this| {
                        this.child(
                            div()
                                .debug_selector(move || format!("team-log-sender-{}", entry.id))
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_semibold()
                                .child(sender(&message.from)),
                        )
                    })
                    .when(from.is_some_and(|member| member.leader), |this| {
                        this.child(Icon::new(Glyph::Crown).size_3().text_color(muted))
                    })
                    .child(div().text_xs().text_color(muted).child(clock(entry.at)))
                    .children(delivery),
            )
            .child(
                v_flex()
                    // Under the name, past the sender's mark.
                    .pl(SENDER_MARK + rems(0.5))
                    .gap_1()
                    .child(div().text_sm().whitespace_normal().child(body))
                    .children(message.file.as_ref().map(|file| {
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t!("team_log.in_file", path = file.display().to_string()))
                    }))
                    .children(fold),
            )
            .into_any_element()
    }
}
