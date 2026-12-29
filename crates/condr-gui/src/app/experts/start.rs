//! Start on a Team (ADR 0082): the Workspace its Leader starts in and what it is asked.
//! The dialog stays until the Server answers; a refusal sits under the Workspace, and a
//! started Team shows its new Tab, the Leader beside the Team log.

use super::*;
use condr_core::WorkspaceId;
use condr_core::protocol::{Failure, TeamMemberStarted, TeamResponse, TeamStart};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::select::{SearchableVec, Select, SelectItem, SelectState};

/// One Workspace Start offers.
#[derive(Clone)]
pub(in crate::app) struct WorkspaceItem {
    id: WorkspaceId,
    name: SharedString,
}

impl SelectItem for WorkspaceItem {
    type Value = WorkspaceId;

    fn title(&self) -> SharedString {
        self.name.clone()
    }

    fn value(&self) -> &WorkspaceId {
        &self.id
    }
}

pub(in crate::app) struct StartForm {
    pub(in crate::app) key: ConnectionKey,
    pub(in crate::app) team: String,
    pub(in crate::app) workspace: Entity<SelectState<SearchableVec<WorkspaceItem>>>,
    pub(in crate::app) message: Entity<TextareaState>,
    pub(in crate::app) error: Option<String>,
    /// Sent, and not answered yet.
    pub(in crate::app) pending: bool,
}

impl Condr {
    /// Start on the Team `name` of the page's Device: in the Workspace the main window
    /// shows when it is on that Device, else the first.
    pub(in crate::app) fn open_start_team(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.experts.device else {
            return;
        };
        let Some(connection) = self.connection(key) else {
            return;
        };
        let (items, viewed) = connection
            .presented_session()
            .map(|session| {
                let items: Vec<WorkspaceItem> = session
                    .workspaces()
                    .iter()
                    .map(|workspace| WorkspaceItem {
                        id: workspace.id(),
                        name: workspace.name().to_owned().into(),
                    })
                    .collect();
                (
                    items,
                    connection.viewed(session).map(|(workspace, _)| workspace),
                )
            })
            .unwrap_or_default();
        let selected = items
            .iter()
            .position(|item| Some(item.id) == viewed)
            .or((!items.is_empty()).then_some(0))
            .map(IndexPath::new);
        let workspace = cx.new(|cx| {
            SelectState::new(SearchableVec::new(items), selected, window, cx).searchable(true)
        });
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 8)
                .placeholder(t!("experts.start.message_placeholder"))
        });
        self.experts.start = Some(StartForm {
            key,
            team: name.clone(),
            workspace,
            message: message.clone(),
            error: None,
            pending: false,
        });
        let owner = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            window.open_modal(cx, move |dialog, window, cx| {
                let (content_owner, ok_owner, close_owner) =
                    (owner.clone(), owner.clone(), owner.clone());
                let (pending, can_start) = owner
                    .upgrade()
                    .and_then(|condr| {
                        let start = condr.read(cx).experts.start.as_ref()?;
                        let chosen = start.workspace.read(cx).selected_value().is_some();
                        Some((start.pending, chosen && !start.pending))
                    })
                    .unwrap_or_default();
                dialog
                    .title(t!("experts.start.title", name = name))
                    // Its rows are text: the width follows the interface font.
                    .w(rems(32.).to_pixels(window.rem_size()))
                    .content(move |body, _, cx| {
                        let Some(condr) = content_owner.upgrade() else {
                            return body;
                        };
                        let Some(start) = condr.read(cx).experts.start.as_ref() else {
                            return body;
                        };
                        body.child(render_start(start, cx))
                    })
                    .footer(
                        DialogFooter::new()
                            .child(
                                Button::new("dialog-cancel")
                                    .debug_selector(|| "dialog-cancel".into())
                                    .label(t!("dialogs.cancel"))
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(Box::new(Cancel), cx)
                                    }),
                            )
                            .child(
                                Button::new("dialog-primary-action")
                                    .debug_selector(|| "dialog-primary-action".into())
                                    .primary()
                                    .loading(pending)
                                    .disabled(!can_start)
                                    .label(t!("experts.start.submit"))
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(
                                            Box::new(Confirm { secondary: false }),
                                            cx,
                                        )
                                    }),
                            )
                            .takes_enter(),
                    )
                    .on_ok(move |_, _, cx| {
                        // The answer closes it.
                        let _ = ok_owner.update(cx, |this, cx| this.submit_start_team(cx));
                        false
                    })
                    .on_close(move |_, _, cx| {
                        let _ = close_owner.update(cx, |this, _| this.experts.start = None);
                    })
            });
            message.update(cx, |message, cx| message.focus(window, cx));
        });
    }

    fn submit_start_team(&mut self, cx: &mut Context<Self>) {
        let Some(start) = &self.experts.start else {
            return;
        };
        if start.pending {
            return;
        }
        let Some(workspace) = start.workspace.read(cx).selected_value().copied() else {
            return;
        };
        let message = start.message.read(cx).value().to_string();
        let message = (!message.trim().is_empty()).then_some(message);
        let (key, team) = (start.key, start.team.clone());
        let sent = self.connection_mut(key).and_then(|connection| {
            connection.device_teams.send(
                &mut connection.outbox,
                TeamRequest::StartTeam(TeamStart {
                    team,
                    workspace: Some(workspace),
                    message,
                    caller: None,
                }),
                TeamPurpose::Start,
            )
        });
        let device = self
            .connection(key)
            .map(|connection| connection.label.clone())
            .unwrap_or_default();
        let start = self.experts.start.as_mut().expect("checked");
        match sent {
            Some(_) => {
                start.pending = true;
                start.error = None;
            }
            None => start.error = Some(t!("experts.not_connected", device = device).into()),
        }
        cx.notify();
    }

    /// The Server answered Start: the dialog closes on the new Tab's Leader, or keeps the
    /// refusal under its Workspace. A dialog closed meanwhile takes the person nowhere.
    pub(in crate::app) fn team_started(
        &mut self,
        key: ConnectionKey,
        result: Result<TeamResponse, Failure>,
        cx: &mut Context<Self>,
    ) {
        let open = self
            .experts
            .start
            .as_ref()
            .is_some_and(|start| start.key == key && start.pending);
        match result {
            Ok(TeamResponse::StartTeam(TeamMemberStarted {
                member, warnings, ..
            })) if open => {
                self.experts.start = None;
                self.in_window(self.main_window(), cx, move |this, window, cx| {
                    // `close_dialog` skips the dialog's own `on_close`; `start` is gone already.
                    window.close_dialog(cx);
                    this.select_pane(key, member.pane, window, cx);
                    for warning in warnings {
                        window.push_notification(Notification::warning(warning), cx);
                    }
                });
            }
            Ok(_) => {}
            Err(error) => match self.experts.start.as_mut().filter(|_| open) {
                Some(start) => {
                    start.pending = false;
                    start.error = Some(error.message);
                }
                None => self.report_error(t!("experts.request_failed", error = error.message), cx),
            },
        }
        cx.notify();
    }
}

/// The dialog's fields: the Workspace with its refusal under it, then the message.
fn render_start(start: &StartForm, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let label = |text: Cow<'static, str>| div().text_sm().child(text.into_owned());
    let no_workspace = start.workspace.read(cx).selected_value().is_none();
    v_flex()
        .debug_selector(|| "team-start".into())
        .gap_4()
        .child(
            v_flex()
                .gap_1()
                .child(label(t!("experts.start.workspace")))
                .child(
                    div()
                        .debug_selector(|| "team-start-workspace".into())
                        .child(Select::new(&start.workspace)),
                )
                .when(no_workspace, |this| {
                    this.child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(t!("experts.start.no_workspaces")),
                    )
                })
                .children(crate::widgets::dialogs::field_error(
                    start.error.clone(),
                    cx,
                )),
        )
        .child(
            v_flex()
                .gap_1()
                .child(label(t!("experts.start.message")))
                .child(
                    div()
                        .debug_selector(|| "team-start-message".into())
                        .child(Textarea::new(&start.message)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t!("experts.start.message_hint")),
                ),
        )
        .into_any_element()
}
