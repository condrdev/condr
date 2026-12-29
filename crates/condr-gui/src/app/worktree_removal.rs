//! Remove Worktree (ADR 0085): one dialog that says what goes before anything does: the
//! files with changes, which make it a forced removal, the teardown that runs first, and
//! the branch, deleted when the person leaves it checked. A teardown that fails keeps the
//! worktree and offers to remove it without the teardown.

use super::*;
use condr_core::protocol::{
    Failure, RemovalPreview, WorkspaceQuery, WorktreeRequest, WorktreeTeardown, kind,
};
use gpui_kit::component::checkbox::Checkbox;
use rust_i18n::t;

/// The open Remove Worktree dialog, and a removal sent from it.
#[derive(Default)]
pub(super) struct RemovalState {
    pub(super) dialog: Option<RemovalDialog>,
    pub(super) pending: Option<PendingRemoval>,
}

/// What the open Remove Worktree dialog shows; the next one replaces it.
pub(super) struct RemovalDialog {
    key: ConnectionKey,
    workspace_id: WorkspaceId,
    request_id: u64,
    preview: Option<Result<RemovalPreview, String>>,
    /// The person's choice for the branch; `None` keeps the default, on once merged.
    delete_branch: Option<bool>,
}

/// A removal sent, until its answer: a refusal offers it again without the teardown.
pub(super) struct PendingRemoval {
    key: ConnectionKey,
    request_id: u64,
    command: LayoutCommand,
}

impl RemovalDialog {
    #[cfg(all(feature = "test-support", target_os = "macos"))]
    pub(super) fn is_previewed(&self) -> bool {
        self.preview.is_some()
    }

    fn delete_branch(&self) -> bool {
        self.delete_branch.unwrap_or_else(
            || matches!(&self.preview, Some(Ok(preview)) if preview.unmerged == Some(0)),
        )
    }
}

impl Condr {
    pub(super) fn confirm_remove_worktree_on(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
        workspace_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let request_id = self
            .connection_mut(key)
            .and_then(|connection| {
                connection
                    .outbox
                    .call(WorktreeRequest::PreviewWorktreeRemoval(WorkspaceQuery {
                        workspace_id,
                    }))
            })
            .unwrap_or_default();
        self.worktree_removal.dialog = Some(RemovalDialog {
            key,
            workspace_id,
            request_id,
            preview: None,
            delete_branch: None,
        });
        let owner = cx.weak_entity();
        let title: SharedString =
            t!("dialogs.remove_worktree.title", workspace = workspace_name).into();
        window.defer(cx, move |window, cx| {
            window.open_modal(cx, move |dialog, _, cx| {
                let (body_owner, remove_owner) = (owner.clone(), owner.clone());
                let forced = owner.upgrade().is_some_and(|condr| {
                    matches!(
                        condr.read(cx).worktree_removal.dialog.as_ref().and_then(|dialog| dialog.preview.as_ref()),
                        Some(Ok(preview)) if preview.change_count > 0
                    )
                });
                dialog
                    .title(title.clone())
                    .content(move |body, _, cx| body.child(render_removal(&body_owner, cx)))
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
                                    .danger()
                                    .label(if forced {
                                        t!("dialogs.remove_worktree.ok_force")
                                    } else {
                                        t!("dialogs.remove_worktree.ok")
                                    })
                                    .on_click(move |_, window, cx| {
                                        let removed = remove_owner
                                            .update(cx, |this, cx| this.remove_worktree(cx))
                                            .unwrap_or(false);
                                        if removed {
                                            window.close_dialog(cx);
                                        }
                                    }),
                            )
                            .takes_enter(),
                    )
            });
        });
    }

    /// The preview the open dialog waits on.
    pub(super) fn land_worktree_removal(
        &mut self,
        key: ConnectionKey,
        request_id: u64,
        result: Result<RemovalPreview, String>,
    ) -> bool {
        let Some(dialog) = self
            .worktree_removal
            .dialog
            .as_mut()
            .filter(|dialog| dialog.key == key && dialog.request_id == request_id)
        else {
            return false;
        };
        dialog.preview = Some(result);
        true
    }

    /// Sends the removal the dialog describes; `false` while there is nothing to send yet.
    fn remove_worktree(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(dialog) = self.worktree_removal.dialog.take() else {
            return false;
        };
        let Some(Ok(preview)) = &dialog.preview else {
            self.worktree_removal.dialog = Some(dialog);
            return false;
        };
        let command = LayoutCommand::RemoveWorktree {
            workspace_id: dialog.workspace_id,
            force: preview.change_count > 0,
            delete_branch: preview.branch.is_some() && dialog.delete_branch(),
            // The dialog showed it: removing approves it as shown, and the Server refuses
            // when the file says otherwise by now.
            teardown: match &preview.teardown {
                Some(command) => WorktreeTeardown::Run(Some(command.clone())),
                None => WorktreeTeardown::IfApproved,
            },
        };
        self.send_removal(dialog.key, command, cx);
        true
    }

    fn send_removal(&mut self, key: ConnectionKey, command: LayoutCommand, cx: &mut Context<Self>) {
        if let Some(request_id) = self.send_layout_to(key, command.clone()) {
            self.worktree_removal.pending = Some(PendingRemoval {
                key,
                request_id,
                command,
            });
        }
        cx.notify();
    }

    /// A removal refused because its teardown failed: the reason, and Remove anyway
    /// without it. `false` for any other refusal, changes found since the preview
    /// included, which is a toast.
    pub(super) fn removal_refused(
        &mut self,
        key: ConnectionKey,
        request_id: u64,
        failure: &Failure,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(pending) = self
            .worktree_removal
            .pending
            .take_if(|pending| pending.key == key && pending.request_id == request_id)
        else {
            return false;
        };
        if !failure.is(kind::TEARDOWN_FAILED) {
            return false;
        }
        let LayoutCommand::RemoveWorktree {
            workspace_id,
            force,
            delete_branch,
            teardown: WorktreeTeardown::Run(_) | WorktreeTeardown::IfApproved,
        } = pending.command
        else {
            return false;
        };
        let owner = cx.weak_entity();
        let handle = self.active_view().handle;
        let reason: SharedString = failure.message.clone().into();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let buttons = AlertButtons {
                    ok: t!("dialogs.remove_worktree.skip_teardown").into(),
                    ok_variant: ButtonVariant::Danger,
                    cancel: t!("dialogs.cancel").into(),
                };
                window.open_alert(cx, buttons, move |alert, _, cx| {
                    let owner = owner.clone();
                    alert
                        .title(t!("dialogs.remove_worktree.teardown_failed"))
                        .description(
                            div()
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_size(cx.theme().mono_font_size)
                                .whitespace_normal()
                                .child(reason.clone()),
                        )
                        .on_ok(move |_, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.send_removal(
                                    key,
                                    LayoutCommand::RemoveWorktree {
                                        workspace_id,
                                        force,
                                        delete_branch,
                                        teardown: WorktreeTeardown::Skip,
                                    },
                                    cx,
                                )
                            });
                            true
                        })
                });
            });
        });
        true
    }
}

fn render_removal(owner: &WeakEntity<Condr>, cx: &App) -> AnyElement {
    let Some(condr) = owner.upgrade() else {
        return div().into_any_element();
    };
    let condr = condr.read(cx);
    let theme = cx.theme();
    let muted = |text: String| {
        div()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(text)
    };
    let Some(dialog) = condr.worktree_removal.dialog.as_ref() else {
        return div().into_any_element();
    };
    let preview = match &dialog.preview {
        None => return muted(t!("directory.loading").into_owned()).into_any_element(),
        Some(Err(error)) => return muted(error.clone()).into_any_element(),
        Some(Ok(preview)) => preview,
    };
    let changes = (preview.change_count > 0).then(|| {
        let count = preview.change_count;
        let more = count as usize - preview.changes.len().min(count as usize);
        v_flex()
            .debug_selector(|| "worktree-removal-changes".into())
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .text_color(theme.danger)
                    .child(if count == 1 {
                        t!("dialogs.remove_worktree.changes.one", count = count)
                    } else {
                        t!("dialogs.remove_worktree.changes.other", count = count)
                    }),
            )
            .children(
                preview
                    .changes
                    .iter()
                    .map(|path| div().text_sm().child(path.clone())),
            )
            .when(more > 0, |list| {
                list.child(muted(
                    t!("dialogs.remove_worktree.more", count = more).into_owned(),
                ))
            })
    });
    let teardown = preview.teardown.as_ref().map(|command| {
        v_flex()
            .debug_selector(|| "worktree-removal-teardown".into())
            .gap_1()
            .child(
                div()
                    .text_sm()
                    .child(t!("dialogs.remove_worktree.teardown")),
            )
            .child(
                div()
                    .font_family(theme.mono_font_family.clone())
                    .text_size(theme.mono_font_size)
                    .child(command.clone()),
            )
            .when(!preview.teardown_approved, |this| {
                this.child(muted(
                    t!("dialogs.remove_worktree.teardown_new").into_owned(),
                ))
            })
    });
    let branch = preview.branch.as_ref().map(|branch| {
        let owner = owner.clone();
        let checked = dialog.delete_branch();
        v_flex()
            .gap_1()
            .child(
                div()
                    .debug_selector(|| "worktree-removal-branch".into())
                    .child(
                        Checkbox::new("worktree-removal-branch")
                            .label(SharedString::from(
                                t!("dialogs.remove_worktree.delete_branch", branch = branch)
                                    .into_owned(),
                            ))
                            .checked(checked)
                            .on_click(move |checked, _, cx| {
                                let checked = *checked;
                                let _ = owner.update(cx, |this, cx| {
                                    if let Some(dialog) = this.worktree_removal.dialog.as_mut() {
                                        dialog.delete_branch = Some(checked);
                                    }
                                    cx.notify();
                                });
                            }),
                    ),
            )
            .children(
                preview
                    .unmerged
                    .filter(|unmerged| *unmerged > 0)
                    .map(|unmerged| {
                        div()
                            .pl(rems(1.5))
                            .text_sm()
                            .text_color(if checked {
                                theme.danger
                            } else {
                                theme.muted_foreground
                            })
                            .child(if unmerged == 1 {
                                t!("dialogs.remove_worktree.unmerged.one", count = unmerged)
                            } else {
                                t!("dialogs.remove_worktree.unmerged.other", count = unmerged)
                            })
                    }),
            )
    });
    v_flex()
        .gap_3()
        .child(muted(
            t!(
                "dialogs.remove_worktree.folder",
                folder = preview.root_directory.display().to_string()
            )
            .into_owned(),
        ))
        .children(changes)
        .children(teardown)
        .children(branch)
        .into_any_element()
}
