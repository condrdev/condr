//! Start on a Team (ADR 0120): the Workspace its group chat opens in. The dialog stays until
//! the Server answers; a refusal sits under the Workspace, and a started Team shows its group
//! chat, where the person says what it is for.

use super::*;
use condr_core::WorkspaceId;
use condr_core::protocol::{Failure, GroupStarted};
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
    pub(in crate::app) error: Option<String>,
    /// The Call that was sent and not answered yet.
    pub(in crate::app) pending: Option<u64>,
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
        self.experts.start = Some(StartForm {
            key,
            team: name.clone(),
            workspace,
            error: None,
            pending: None,
        });
        let owner = cx.weak_entity();
        // Enter starts: the Workspace the window shows is chosen already.
        let submit = cx.focus_handle();
        window.defer(cx, move |window, cx| {
            let first = submit.clone();
            window.open_modal(cx, move |dialog, window, cx| {
                let submit = submit.clone();
                let (content_owner, ok_owner, start_owner, close_owner) =
                    (owner.clone(), owner.clone(), owner.clone(), owner.clone());
                let (pending, can_start) = owner
                    .upgrade()
                    .and_then(|condr| {
                        let start = condr.read(cx).experts.start.as_ref()?;
                        let chosen = start.workspace.read(cx).selected_value().is_some();
                        let pending = start.pending.is_some();
                        Some((pending, chosen && !pending))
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
                                    .track_focus(&submit)
                                    .primary()
                                    .loading(pending)
                                    .disabled(!can_start)
                                    .label(t!("experts.start.submit"))
                                    // The Workspace's menu would take a `Confirm` for its own.
                                    .on_click(move |_, _, cx| {
                                        let _ = start_owner
                                            .update(cx, |this, cx| this.submit_start_team(cx));
                                    }),
                            ),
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
            first.focus(window, cx);
        });
    }

    fn submit_start_team(&mut self, cx: &mut Context<Self>) {
        let Some(start) = &self.experts.start else {
            return;
        };
        if start.pending.is_some() {
            return;
        }
        let Some(workspace) = start.workspace.read(cx).selected_value().copied() else {
            return;
        };
        let (key, team) = (start.key, start.team.clone());
        let sent = self.start_group(key, team, workspace);
        let device = self
            .connection(key)
            .map(|connection| connection.label.clone())
            .unwrap_or_default();
        let start = self.experts.start.as_mut().expect("checked");
        start.pending = sent;
        start.error = match sent {
            Some(_) => None,
            None => Some(t!("experts.not_connected", device = device).into()),
        };
        cx.notify();
    }

    /// The connection to `key` ended, and with it the answer to the dialog's Start.
    pub(in crate::app) fn start_lost(&mut self, key: ConnectionKey) {
        let connection = self.connection(key);
        let device = connection.map_or_else(String::new, |it| it.label.to_string());
        let start = self.experts.start.as_mut();
        if let Some(start) = start.filter(|start| start.key == key && start.pending.is_some()) {
            start.pending = None;
            start.error = Some(t!("experts.not_connected", device = device).into());
        }
    }

    /// The Server answered the dialog's Start, if the Call `id` is that: it closes on the new
    /// group chat, or keeps the refusal under its Workspace.
    pub(in crate::app) fn start_answered(
        &mut self,
        key: ConnectionKey,
        id: u64,
        outcome: &Result<GroupStarted, Failure>,
        cx: &mut Context<Self>,
    ) -> bool {
        let asked = |start: &&mut StartForm| start.key == key && start.pending == Some(id);
        let Some(start) = self.experts.start.as_mut().filter(asked) else {
            return false;
        };
        match outcome {
            Ok(started) => {
                let group = started.group;
                self.experts.start = None;
                self.in_window(self.main_window(), cx, move |this, window, cx| {
                    // `close_dialog` skips the dialog's own `on_close`; `start` is gone already.
                    window.close_dialog(cx);
                    this.select_pane(key, group, window, cx);
                });
            }
            Err(failure) => {
                start.pending = None;
                start.error = Some(failure.message.clone());
            }
        }
        cx.notify();
        true
    }
}

/// The dialog's one field: the Workspace, with its refusal under it.
fn render_start(start: &StartForm, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let no_workspace = start.workspace.read(cx).selected_value().is_none();
    v_flex()
        .debug_selector(|| "team-start".into())
        .gap_4()
        .child(
            v_flex()
                .gap_1()
                .child(div().text_sm().child(t!("experts.start.workspace")))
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
        .into_any_element()
}
