//! Tasks mode's title and the toolbar over its cards: the scope's menu on the left,
//! Layout on the right (ADR 0068, ADR 0092).

use super::*;
use crate::widgets::device_menu::{DeviceMenu, DeviceMenuRow, ScopeRow};
use gpui_kit::component::button::ButtonGroup;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::separator::Separator;
use gpui_kit::component::switch::Switch;
use rust_i18n::t;

impl Condr {
    pub(super) fn set_tasks_layout(&mut self, layout: TasksLayout, cx: &mut Context<Self>) {
        self.tasks_view_mut().tasks.prefs.layout = layout;
        self.schedule_state_save(cx);
        cx.notify();
    }

    pub(super) fn set_tasks_density(&mut self, density: TasksDensity, cx: &mut Context<Self>) {
        self.tasks_view_mut().tasks.prefs.density = density;
        self.schedule_state_save(cx);
        cx.notify();
    }

    /// Tasks mode's title in the title bar, where the Tab strip was, as the Ports page's;
    /// in Tasks mode it ends with Open in New Window, where a detached window has Bring
    /// Back (ADR 0069).
    pub(in crate::app) fn render_tasks_title(
        &self,
        open_in_new_window: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        h_flex()
            .debug_selector(|| "tasks-title".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_2()
            .items_center()
            .px_2()
            .child(Icon::new(CondrIconName::SquareKanban).size_4())
            .child(div().text_sm().child(t!("tasks.title").into_owned()))
            .text_color(cx.theme().foreground)
            .child(div().flex_1())
            .when(open_in_new_window, |this| {
                this.child(
                    Button::new("tasks-open-in-new-window")
                        .debug_selector(|| "tasks-open-in-new-window".into())
                        .ghost()
                        .small()
                        .icon(Icon::new(gpui_kit::assets::IconName::SquareArrowUpRight))
                        .label(t!("tasks.open_in_new_window"))
                        // Inside the title bar an unclaimed press starts a window move on
                        // Windows.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.open_in_new_window(WindowScope::Tasks, window, cx)
                            });
                        }),
                )
            })
            .into_any_element()
    }

    /// Over the cards and the interaction area, the pages' toolbar: the scope on the left,
    /// left out without any Device, and Layout on the right. Only the sidebar's Tasks row
    /// leaves Tasks (ADR 0092, ADR 0094).
    pub(super) fn tasks_toolbar(
        &self,
        prefs: TasksPrefs,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let scope = if self.connections.is_empty() {
            div().into_any_element()
        } else {
            self.render_scope_menu(prefs.scope, cx)
        };
        crate::widgets::pages::page_toolbar(scope, self.render_layout_popover(cx), cx)
            .debug_selector(|| "tasks-toolbar".into())
    }

    /// Layout: List or Board, and whether the Board's cards are compact; the List's rows
    /// always are.
    pub(super) fn render_layout_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.weak_entity();
        Popover::new("tasks-layout-popover")
            .anchor(Anchor::TopRight)
            .trigger(
                Button::new("tasks-layout")
                    .debug_selector(|| "tasks-layout".into())
                    .ghost()
                    .icon(Icon::new(IconName::LayoutDashboard))
                    .label(t!("tasks.layout.button")),
            )
            .content(move |_, _, cx| {
                let prefs = owner
                    .upgrade()
                    .map(|owner| owner.read(cx).tasks_view().tasks.prefs)
                    .unwrap_or_default();
                let board = prefs.layout == TasksLayout::Board;
                let (layout_owner, density_owner) = (owner.clone(), owner.clone());
                let layout = ButtonGroup::new("tasks-layout-toggle")
                    .outline()
                    .small()
                    .w_full()
                    .child(
                        Button::new("tasks-layout-list")
                            .debug_selector(|| "tasks-layout-list".into())
                            .flex_1()
                            .icon(Icon::new(gpui_kit::assets::IconName::Table))
                            .label(t!("tasks.layout.list"))
                            .selected(!board),
                    )
                    .child(
                        Button::new("tasks-layout-board")
                            .debug_selector(|| "tasks-layout-board".into())
                            .flex_1()
                            .icon(Icon::new(gpui_kit::assets::IconName::Kanban))
                            .label(t!("tasks.layout.board"))
                            .selected(board),
                    )
                    .on_click(move |selected, _, cx| {
                        let layout = if selected.first() == Some(&1) {
                            TasksLayout::Board
                        } else {
                            TasksLayout::List
                        };
                        let _ =
                            layout_owner.update(cx, |this, cx| this.set_tasks_layout(layout, cx));
                    });
                let compact = Switch::new("tasks-compact")
                    .checked(prefs.density == TasksDensity::Compact)
                    .on_click(move |compact, _, cx| {
                        let density = if *compact {
                            TasksDensity::Compact
                        } else {
                            TasksDensity::Cards
                        };
                        let _ = density_owner
                            .update(cx, |this, cx| this.set_tasks_density(density, cx));
                    });
                let muted = cx.theme().muted_foreground;
                // The layout leads; its options sit under a rule in the secondary colour,
                // and the List, whose rows are always compact, has none.
                v_flex()
                    .w(rems(16.))
                    .gap_2()
                    .child(layout)
                    .when(board, |this| {
                        this.child(Separator::horizontal()).child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .text_sm()
                                .text_color(muted)
                                .child(Icon::new(gpui_kit::assets::IconName::Rows2).small())
                                .child(t!("tasks.compact_cards.label").into_owned())
                                .child(div().flex_1())
                                // Kit's unchecked track all but vanishes on a popover; the
                                // word says the state.
                                .child(div().text_xs().child(
                                    if prefs.density == TasksDensity::Compact {
                                        t!("tasks.compact_cards.on").into_owned()
                                    } else {
                                        t!("tasks.compact_cards.off").into_owned()
                                    },
                                ))
                                .child(
                                    div()
                                        .debug_selector(|| "tasks-compact".into())
                                        .child(compact),
                                ),
                        )
                    })
            })
            .into_any_element()
    }

    /// `MacBook › api-server ▾`: the scope as a breadcrumb that opens a grouped tree:
    /// All, then each Device over its Workspaces, worktrees under their repository, each
    /// row with its Agent count on the right.
    pub(super) fn render_scope_menu(
        &self,
        scope: TasksScope,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scope = self.effective_tasks_scope(scope);
        let row = |kind: ScopeRow, name: String, each: TasksScope| DeviceMenuRow {
            kind,
            name: name.into(),
            count: Some(
                self.task_cards(each)
                    .iter()
                    .map(|(_, cards)| cards.len())
                    .sum(),
            ),
            selected: each == scope,
            enabled: true,
            key: each,
        };
        let mut crumbs = Vec::new();
        let mut groups = vec![vec![row(
            ScopeRow::All,
            t!("tasks.scope.all").into_owned(),
            TasksScope::All,
        )]];
        for connection in &self.connections {
            let Some(server) = connection.model.server_id() else {
                continue;
            };
            // Each Device starts a group under a rule.
            groups.push(vec![row(
                connection.menu_row(),
                connection.label.clone(),
                TasksScope::Device(server),
            )]);
            let group = groups.last_mut().expect("just pushed");
            if scope == TasksScope::Device(server) {
                crumbs.push(connection.label.clone());
            }
            let Some(session) = connection.presented_session() else {
                continue;
            };
            let parent_of = |workspace: &Workspace| {
                workspace
                    .worktree()
                    .map(|association| association.parent_workspace_id())
                    .filter(|parent| session.workspace(*parent).is_some())
            };
            for repository in session
                .workspaces()
                .iter()
                .filter(|each| parent_of(each).is_none())
            {
                let repository_scope = TasksScope::Workspace(server, repository.id());
                group.push(row(
                    ScopeRow::Workspace,
                    repository.name().to_owned(),
                    repository_scope,
                ));
                if scope == repository_scope {
                    crumbs.extend([connection.label.clone(), repository.name().to_owned()]);
                }
                for worktree in session
                    .workspaces()
                    .iter()
                    .filter(|each| parent_of(each) == Some(repository.id()))
                {
                    let worktree_scope = TasksScope::Workspace(server, worktree.id());
                    group.push(row(
                        ScopeRow::Worktree,
                        worktree.name().to_owned(),
                        worktree_scope,
                    ));
                    if scope == worktree_scope {
                        crumbs.extend([
                            connection.label.clone(),
                            repository.name().to_owned(),
                            worktree.name().to_owned(),
                        ]);
                    }
                }
            }
        }
        if scope == TasksScope::All {
            crumbs.push(t!("tasks.scope.all").into_owned());
        }
        let owner = cx.weak_entity();
        DeviceMenu::new(
            "tasks-scope",
            crumbs.join(" › "),
            groups,
            move |each, _, cx| {
                let _ = owner.update(cx, |this, cx| this.set_tasks_scope(each, cx));
            },
        )
        .into_any_element()
    }
}
