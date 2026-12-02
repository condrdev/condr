//! Run Command (ADR 0084): the `[run]` commands of a Workspace's `condr.toml`, listed in a
//! dialog when it opens, from the Workspace's menu or the Command Palette. A command runs
//! in a Tab of its own, after the person approved its exact text once.

use super::*;
use condr_core::protocol::RunCommandEntry;
use rust_i18n::t;

/// What the open Run Command dialog lists; the next one replaces it.
pub(super) struct RunListing {
    key: ConnectionKey,
    workspace_id: WorkspaceId,
    request_id: u64,
    listed: Option<Result<Vec<RunCommandEntry>, String>>,
}

impl RunListing {
    #[cfg(all(feature = "test-support", target_os = "macos"))]
    pub(super) fn is_listed(&self) -> bool {
        self.listed.is_some()
    }
}

impl Condr {
    /// Run Command on the Workspace this window shows.
    pub(super) fn prompt_run_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, session, workspace_id, _)) = self.presented() else {
            return;
        };
        let Some(name) = session
            .workspace(workspace_id)
            .map(|workspace| workspace.name().to_owned())
        else {
            return;
        };
        self.open_run_commands(key, workspace_id, name, window, cx);
    }

    /// Asks the Server for the Workspace's `[run]` commands and opens the dialog that lists
    /// them as they come.
    pub(super) fn open_run_commands(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        workspace_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request_id = self
            .send_request(key, |server_id, session_id, request_id| {
                ClientMessage::RepositorySettings {
                    server_id,
                    session_id,
                    request_id,
                    workspace_id,
                }
            })
            .unwrap_or_default();
        self.run_listing = Some(RunListing {
            key,
            workspace_id,
            request_id,
            listed: None,
        });
        let owner = cx.weak_entity();
        let title: SharedString = t!("run.title", workspace = workspace_name).into();
        window.defer(cx, move |window, cx| {
            window.open_dialog(cx, move |dialog, _, _| {
                let owner = owner.clone();
                dialog
                    .title(title.clone())
                    .content(move |body, _, cx| body.child(render_run_commands(&owner, cx)))
                    .footer(
                        DialogFooter::new().child(
                            Button::new("dialog-cancel")
                                .debug_selector(|| "dialog-cancel".into())
                                .label(t!("dialogs.cancel"))
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(Cancel), cx)
                                }),
                        ),
                    )
            });
        });
    }

    /// The answer the open dialog waits on.
    /// Whether the open Run Command dialog waits for `request_id`'s answer.
    pub(super) fn run_listing_waits_for(&self, key: ConnectionKey, request_id: u64) -> bool {
        self.run_listing
            .as_ref()
            .is_some_and(|listing| listing.key == key && listing.request_id == request_id)
    }

    pub(super) fn land_run_commands(
        &mut self,
        key: ConnectionKey,
        request_id: u64,
        result: Result<Vec<RunCommandEntry>, String>,
    ) -> bool {
        let Some(listing) = self
            .run_listing
            .as_mut()
            .filter(|listing| listing.key == key && listing.request_id == request_id)
        else {
            return false;
        };
        listing.listed = Some(result);
        true
    }

    /// Runs `entry` in its Tab, asking first when its text is not approved yet.
    fn run_command(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        entry: RunCommandEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (approved, name, command) = (entry.approved, entry.name.clone(), entry.command.clone());
        let send =
            move |this: &mut Condr, approve: bool, window: &mut Window, cx: &mut Context<Condr>| {
                this.send_presenting_layout_to(
                    key,
                    LayoutCommand::RunCommand {
                        workspace_id,
                        name: entry.name.clone(),
                        command: entry.command.clone(),
                        approve,
                    },
                    window,
                    cx,
                );
            };
        if approved {
            send(self, false, window, cx);
            return;
        }
        let owner = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            window.open_alert_dialog(cx, move |alert, _, cx| {
                let owner = owner.clone();
                let send = send.clone();
                let mono = cx.theme().mono_font_family.clone();
                alert
                    .confirm()
                    .title(t!("run.approve_title", name = name.clone()))
                    .description(
                        v_flex()
                            .gap_2()
                            .child(div().font_family(mono).child(command.clone()))
                            .child(t!("dialogs.worktree.run_remembered")),
                    )
                    .ok_text(t!("dialogs.worktree.run"))
                    .cancel_text(t!("dialogs.cancel"))
                    .on_ok(move |_, window, cx| {
                        let send = send.clone();
                        let _ = owner.update(cx, |this, cx| send(this, true, window, cx));
                        true
                    })
            });
        });
    }
}

fn render_run_commands(owner: &WeakEntity<Condr>, cx: &App) -> AnyElement {
    let Some(condr) = owner.upgrade() else {
        return div().into_any_element();
    };
    let condr = condr.read(cx);
    let theme = cx.theme();
    let muted = |text: SharedString| {
        div()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(text)
            .into_any_element()
    };
    let Some(listing) = condr.run_listing.as_ref() else {
        return div().into_any_element();
    };
    let (key, workspace_id) = (listing.key, listing.workspace_id);
    let commands = match &listing.listed {
        None => return muted(t!("directory.loading").into()),
        Some(Err(error)) => return muted(error.clone().into()),
        Some(Ok(commands)) => commands,
    };
    if commands.is_empty() {
        return muted(t!("run.none").into());
    }
    let rows = commands.iter().map(|entry| {
        let owner = owner.clone();
        let id = format!("run-command-{}", entry.name);
        let clicked = entry.clone();
        h_flex()
            .id(SharedString::from(id.clone()))
            .debug_selector(move || id.clone())
            .w_full()
            .min_h_9()
            .px_2()
            .gap_3()
            .rounded(theme.radius)
            .cursor_pointer()
            .hover(|row| row.bg(theme.list_hover))
            .child(div().flex_none().text_sm().child(entry.name.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_family(theme.mono_font_family.clone())
                    .text_color(theme.muted_foreground)
                    .child(entry.command.clone()),
            )
            .on_click(move |_, window, cx| {
                window.close_dialog(cx);
                let entry = clicked.clone();
                let _ = owner.update(cx, |this, cx| {
                    this.run_listing = None;
                    this.run_command(key, workspace_id, entry, window, cx);
                });
            })
    });
    v_flex()
        .debug_selector(|| "run-commands".into())
        .gap_1()
        .children(rows)
        .into_any_element()
}
