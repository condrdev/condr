//! The Team log viewer Pane (ADR 0082): the Workspace's current or last Team run, its
//! Members with their Agents' states and waiting messages, then every message, newest at
//! the bottom, a long one folded.

use super::left_sidebar::agent_sidebar_status;
use super::*;
use condr_core::{
    AgentDisplayState, DeliveryState, MemberStatus, TeamLogEntry, TeamLogEvent, TeamMessage,
};
use rust_i18n::t;

/// A message shows this many lines until unfolded.
const FOLDED_LINES: usize = 6;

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

/// How a sender reads: a Member's name as is, the others in words.
fn sender(from: &str) -> String {
    if from.is_empty() {
        t!("team_log.outside").into_owned()
    } else if let Some(pane) = from.strip_prefix("pane-") {
        t!("team_log.pane", pane = pane).into_owned()
    } else {
        from.to_owned()
    }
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
        let heading = h_flex()
            .gap_2()
            .items_center()
            .child(div().text_sm().font_medium().child(run.team.clone()))
            .when(run.ended, |this| {
                this.child(
                    div()
                        .debug_selector(|| "team-log-ended".into())
                        .text_xs()
                        .text_color(muted)
                        .child(t!("team_log.ended")),
                )
            });
        let members = v_flex().gap_px().children(
            run.members
                .iter()
                .map(|member| self.team_member_row(key, member, cx)),
        );
        let messages = v_flex().gap_3().children(
            entries
                .iter()
                .map(|entry| self.team_log_entry(key, workspace_id, entry, cx)),
        );
        v_flex()
            .id(("team-log", workspace_id.as_u64()))
            .debug_selector(|| "team-log".into())
            .size_full()
            .overflow_y_scroll()
            .when_some(
                self.team_log_scroll.get(&(key, workspace_id)),
                |this, scroll| this.track_scroll(scroll),
            )
            .gap_3()
            .p_3()
            .child(heading)
            .child(members)
            .child(Separator::horizontal().color(cx.theme().border))
            .child(messages)
            .into_any_element()
    }

    /// A Member's row; a click goes to its Pane.
    fn team_member_row(
        &self,
        key: ConnectionKey,
        member: &MemberStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let status = agent_sidebar_status(AgentDisplayState::of(member.state, true));
        let owner = cx.weak_entity();
        let pane = member.pane;
        h_flex()
            .id(SharedString::from(format!(
                "team-log-member-{}",
                member.name
            )))
            .debug_selector(|| format!("team-log-member-{}", member.name))
            .gap_2()
            .px_1()
            .py_0p5()
            .rounded(cx.theme().radius)
            .cursor_pointer()
            .hover(|this| this.bg(cx.theme().list_hover))
            .tooltip(|window, cx| {
                Tooltip::new(t!("team_log.go_to_pane").into_owned()).build(window, cx)
            })
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.select_pane(key, pane, window, cx);
                });
            })
            .text_sm()
            .child(div().font_medium().child(member.name.clone()))
            .child(div().text_color(muted).child(format!(
                "{} · {}",
                member.role,
                member.agent.label()
            )))
            .when(member.leader, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t!("team_log.leader")),
                )
            })
            .child(div().flex_1())
            .child(
                div()
                    .text_xs()
                    .text_color(status.tone.color(cx))
                    .child(status.label),
            )
            .when(member.queued > 0, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(if member.queued == 1 {
                            t!("team_log.waiting.one", count = member.queued)
                        } else {
                            t!("team_log.waiting.other", count = member.queued)
                        }),
                )
            })
            .into_any_element()
    }

    fn team_log_entry(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        entry: &TeamLogEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let line = |text: String| {
            h_flex()
                .gap_2()
                .text_xs()
                .text_color(muted)
                .child(clock(entry.at))
                .child(text)
                .into_any_element()
        };
        match &entry.event {
            TeamLogEvent::Started { team } => line(t!("team_log.started", team = team).into()),
            TeamLogEvent::Joined { member, role, pane } => line(
                t!(
                    "team_log.joined",
                    member = member,
                    role = role,
                    pane = pane.as_u64()
                )
                .into(),
            ),
            TeamLogEvent::Left { member } => line(t!("team_log.left", member = member).into()),
            TeamLogEvent::Ended => line(t!("team_log.ended_at").into()),
            TeamLogEvent::Message(message) => {
                self.team_message(key, workspace_id, entry, message, cx)
            }
        }
    }

    fn team_message(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        entry: &TeamLogEntry,
        message: &TeamMessage,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let unfolded = self
            .team_log_unfolded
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
        let owner = cx.weak_entity();
        let fold = (lines > FOLDED_LINES).then(|| {
            div()
                .id(("team-log-fold", entry.id))
                .debug_selector(move || format!("team-log-fold-{}", entry.id))
                .text_xs()
                .text_color(cx.theme().link)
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
                            if !this.team_log_unfolded.remove(&item) {
                                this.team_log_unfolded.insert(item);
                            }
                            cx.notify();
                        });
                    }
                })
        });
        let deliveries =
            h_flex()
                .gap_2()
                .flex_wrap()
                .text_xs()
                .children(message.deliveries.iter().map(|delivery| {
                    let (label, color) = match delivery.state {
                        DeliveryState::Waiting => (t!("team_log.delivery.waiting"), muted),
                        DeliveryState::Delivered { .. } => {
                            (t!("team_log.delivery.delivered"), cx.theme().success)
                        }
                        DeliveryState::Undelivered => {
                            (t!("team_log.delivery.undelivered"), cx.theme().danger)
                        }
                    };
                    div()
                        .text_color(color)
                        .child(format!("{} {label}", delivery.recipient))
                }));
        v_flex()
            .debug_selector(move || format!("team-log-message-{}", entry.id))
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .text_color(muted)
                    .child(clock(entry.at))
                    .child(format!("{} → {}", sender(&message.from), message.to)),
            )
            .child(div().text_sm().whitespace_normal().child(text))
            .children(message.file.as_ref().map(|file| {
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t!("team_log.in_file", path = file.display().to_string()))
            }))
            .children(fold)
            .child(deliveries)
            .into_any_element()
    }
}
