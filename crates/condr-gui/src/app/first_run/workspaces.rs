//! Step 3: New Workspace's three ways, its forms drawn in place, above the local Device's
//! Workspaces; each one added is made at once and joins the list, the window behind staying
//! where it was (ADR 0105).

use super::super::new_workspace::{NewWorkspaceWay, render_form};
use super::super::settings::SettingsGroup;
use super::*;

pub(super) fn render(
    owner: &WeakEntity<Condr>,
    condr: &Entity<Condr>,
    _: &mut Window,
    cx: &App,
) -> AnyElement {
    let this = condr.read(cx);
    let Some(first_run) = this.first_run.as_ref() else {
        return div().into_any_element();
    };
    let key = first_run.key;
    let can_mutate = this
        .connection(key)
        .is_some_and(ServerConnection::can_mutate);
    let form = this
        .new_workspace
        .as_ref()
        .and_then(|dialog| Some((dialog, dialog.chooser.form?)));
    let open_way = form.map(|(_, way)| way);
    let ways = h_flex().gap_2().children(NewWorkspaceWay::ALL.map(|way| {
        let owner = owner.clone();
        Button::new(SharedString::from(format!("first-run-{}", way.id())))
            .debug_selector(move || format!("first-run-{}", way.id()))
            .icon(way.icon())
            .label(way.title())
            .selected(open_way == Some(way))
            .disabled(!can_mutate)
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    if way == NewWorkspaceWay::OpenProject {
                        this.new_workspace = None;
                        this.choose_workspace_directory_on(key, window, cx);
                    } else if this.begin_new_workspace(key, Some(way), window, cx) {
                        this.focus_new_workspace(window, cx);
                    }
                    cx.notify();
                });
            })
    }));
    let form = form.map(|(dialog, way)| {
        let (cancel, submit) = (owner.clone(), owner.clone());
        v_flex()
            .debug_selector(|| "first-run-form".into())
            .w_full()
            .gap_3()
            .p_4()
            .rounded(cx.theme().radius_lg)
            .border_1()
            .border_color(cx.theme().border)
            .child(render_form(owner, dialog, way, cx))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("first-run-form-cancel")
                            .debug_selector(|| "first-run-form-cancel".into())
                            .ghost()
                            .label(t!("dialogs.cancel"))
                            .on_click(move |_, _, cx| {
                                let _ = cancel.update(cx, |this, cx| {
                                    this.new_workspace = None;
                                    cx.notify();
                                });
                            }),
                    )
                    .child(
                        Button::new("first-run-form-submit")
                            .debug_selector(|| "first-run-form-submit".into())
                            .primary()
                            .label(match way {
                                NewWorkspaceWay::CloneRepository => t!("new_workspace.clone"),
                                _ => t!("new_workspace.create"),
                            })
                            .on_click(move |_, window, cx| {
                                let _ = submit.update(cx, |this, cx| {
                                    this.confirm_new_workspace(window, cx);
                                    cx.notify();
                                });
                            }),
                    ),
            )
    });
    let workspaces = this
        .connection(key)
        .and_then(ServerConnection::session)
        .map(|session| session.workspaces())
        .unwrap_or_default()
        .iter()
        .map(|workspace| {
            let theme = cx.theme();
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .child(
                    Icon::new(IconName::Folder)
                        .small()
                        .text_color(theme.muted_foreground),
                )
                .child(div().flex_none().child(workspace.name().to_owned()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(theme.muted_foreground)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis_start()
                        .child(workspace.root_directory().display().to_string()),
                )
        })
        .collect::<Vec<_>>();
    v_flex()
        .w_full()
        .gap_4()
        .child(ways)
        .children(form)
        .when(!workspaces.is_empty(), |step| {
            step.child(
                div()
                    .debug_selector(|| "first-run-workspaces".into())
                    .w_full()
                    .child(SettingsGroup::new().items(workspaces)),
            )
        })
        .into_any_element()
}
