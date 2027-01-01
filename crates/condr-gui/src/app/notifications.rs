use super::*;
use gpui_kit::{SystemNotification, SystemNotificationResponse};
use rust_i18n::t;

const PANE_TAG_PREFIX: &str = "pane:";

/// One notification per Pane, an Agent's or a program's: a later one replaces the
/// earlier toast, and clicking it opens the Pane.
pub(super) fn pane_notification_tag(key: ConnectionKey, pane_id: PaneId) -> SharedString {
    format!("{PANE_TAG_PREFIX}{key}:{}", pane_id.as_u64()).into()
}

pub(super) fn parse_pane_notification_tag(tag: &str) -> Option<(ConnectionKey, PaneId)> {
    let (key, pane_id) = tag.strip_prefix(PANE_TAG_PREFIX)?.split_once(':')?;
    Some((key.parse().ok()?, PaneId::from_u64(pane_id.parse().ok()?)))
}

impl Condr {
    /// An agent in a Pane the user is not looking at finished or asked a question:
    /// tell the OS notification center. Clicking the toast selects that Pane.
    pub(super) fn notify_agent_change(
        &self,
        key: ConnectionKey,
        pane_id: PaneId,
        previous: Option<&AgentSnapshot>,
        agent: &AgentSnapshot,
        cx: &mut App,
    ) {
        if !self.notifications {
            return;
        }
        // The rule the Server pushes to the Companion by too (ADR 0047). A Blocked that
        // waits for something new replaces the toast without asking for attention again.
        let Some(connection) = self.connection(key) else {
            return;
        };
        let worker = Worker::in_pane(&connection.model, pane_id, agent.kind);
        let label = worker.name();
        let alert = match &worker {
            Worker::Team(_) => AgentAlert::in_group(previous, agent),
            _ => AgentAlert::between(previous, agent),
        };
        let (title, attention) = match alert {
            Some(AgentAlert::Finished) => (t!("notifications.agent.finished", agent = label), true),
            Some(AgentAlert::Failed) => (t!("notifications.agent.failed", agent = label), true),
            Some(AgentAlert::NeedsInput { updated }) => (
                t!("notifications.agent.needs_input", agent = label),
                !updated,
            ),
            None => return,
        };
        let workspace = connection.session().and_then(|session| {
            session
                .workspace_for_pane(pane_id)
                .map(|workspace| workspace.name().to_owned())
        });
        // What it waits for, or why it failed, comes first (ADR 0024): that is what
        // decides whether to come.
        let body = [
            worker.detail(agent),
            workspace,
            // A group chat's Team heads the toast already.
            connection
                .model
                .given_title(pane_id)
                .filter(|title| title != label),
            self.notified_device(connection),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        cx.show_system_notification(SystemNotification {
            tag: pane_notification_tag(key, pane_id),
            title: title.into(),
            body: body.into(),
            actions: Vec::new(),
        });
        // The taskbar button or Dock icon asks for attention too, the way a chat app
        // does; the platform skips it while the window is active. Deferred because the
        // Window is out of its table for the duration of the update this runs in.
        if !attention {
            return;
        }
        let window = self.main_window();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| window.request_attention());
        });
    }

    /// A program in a Pane the user is not looking at asked for a desktop notification
    /// with OSC 9 or 777 (ADR 0054). Its title, or the Pane's, heads the toast.
    pub(super) fn notify_program(
        &self,
        key: ConnectionKey,
        pane_id: PaneId,
        title: Option<String>,
        body: String,
        cx: &mut App,
    ) {
        let title = title.or_else(|| self.connection(key)?.pane_title(pane_id));
        self.notify_pane(key, pane_id, title, Some(body), cx);
    }

    /// A shell command ended in a Pane: the Run configuration whose Tab it is has stopped
    /// starting, and a long one is announced.
    pub(super) fn command_finished(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        exit_code: Option<i32>,
        duration_secs: u64,
        cx: &mut Context<Self>,
    ) {
        self.run_seen(key, pane_id, cx);
        self.notify_command(key, pane_id, exit_code, duration_secs, cx);
    }

    /// A long shell command ended in a Pane the user is not looking at (ADR 0055).
    pub(super) fn notify_command(
        &self,
        key: ConnectionKey,
        pane_id: PaneId,
        exit_code: Option<i32>,
        duration_secs: u64,
        cx: &mut App,
    ) {
        let title = match exit_code {
            Some(code) if code != 0 => t!("notifications.command.failed", code = code),
            _ => t!("notifications.command.finished"),
        };
        let took = match duration_secs {
            0..60 => t!(
                "notifications.command.after_seconds",
                seconds = duration_secs
            ),
            60..3600 => t!(
                "notifications.command.after_minutes",
                minutes = duration_secs / 60,
                seconds = duration_secs % 60
            ),
            _ => t!(
                "notifications.command.after_hours",
                hours = duration_secs / 3600,
                minutes = duration_secs / 60 % 60
            ),
        };
        let pane = self
            .connection(key)
            .and_then(|connection| connection.pane_title(pane_id));
        let body = [Some(took.into_owned()), pane]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        self.notify_pane(
            key,
            pane_id,
            Some(title.into_owned()),
            Some(body.join(" · ")),
            cx,
        );
    }

    /// Posts one notification for the Pane under the notifications switch, unless the
    /// Pane is in front: `title` or "Terminal" heads it, the Workspace and, among several
    /// Devices, the Device's name end its text.
    fn notify_pane(
        &self,
        key: ConnectionKey,
        pane_id: PaneId,
        title: Option<String>,
        body: Option<String>,
        cx: &mut App,
    ) {
        if !self.notifications || self.terminal_input.focused == Some((key, pane_id)) {
            return;
        }
        let Some(connection) = self.connection(key) else {
            return;
        };
        let workspace = connection.session().and_then(|session| {
            session
                .workspace_for_pane(pane_id)
                .map(|workspace| workspace.name().to_owned())
        });
        let body = [
            body.filter(|body| !body.is_empty()),
            workspace,
            self.notified_device(connection),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        cx.show_system_notification(SystemNotification {
            tag: pane_notification_tag(key, pane_id),
            title: title
                .unwrap_or_else(|| t!("terminal.title").into_owned())
                .into(),
            body: body.into(),
            actions: Vec::new(),
        });
    }

    /// The name the sidebar lists the Device by, which ends a notification once more than
    /// one Device is saved (ADR 0060); with only this machine it would always say "Local".
    fn notified_device(&self, connection: &ServerConnection) -> Option<String> {
        (self.connections.len() > 1).then(|| connection.label.clone())
    }

    pub(in crate::app) fn set_notifications(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.notifications == enabled {
            return;
        }
        self.notifications = enabled;
        self.save_notifications(cx);
        cx.notify();
    }

    /// A toast to check that the OS shows them at all; it ignores the switch, since the
    /// user is asking for it.
    pub(in crate::app) fn send_test_notification(&self, cx: &App) {
        cx.show_system_notification(SystemNotification {
            tag: "test".into(),
            title: t!("notifications.test.title").into(),
            body: t!("notifications.test.body").into(),
            actions: Vec::new(),
        });
    }

    pub(super) fn handle_system_notification_response(
        &mut self,
        response: SystemNotificationResponse,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((key, pane_id)) = parse_pane_notification_tag(&response.tag) else {
            return;
        };
        // It shows the Pane whatever Tasks shows (ADR 0092).
        window.activate_window();
        self.select_pane(key, pane_id, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{pane_notification_tag, parse_pane_notification_tag};
    use condr_core::PaneId;

    #[test]
    fn pane_notification_tag_round_trips_and_rejects_foreign_tags() {
        let tag = pane_notification_tag(3, PaneId::from_u64(42));
        assert_eq!(
            parse_pane_notification_tag(&tag),
            Some((3, PaneId::from_u64(42)))
        );
        assert_eq!(parse_pane_notification_tag("pane:3"), None);
        assert_eq!(parse_pane_notification_tag("update:3:42"), None);
    }
}
