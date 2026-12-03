//! The Run widget (ADR 0088), IntelliJ IDEA's: left of Open in, the picked configuration
//! with its dropdown, ▶ to run it or ⟳ to run it again while it runs, and ■ while any runs,
//! with how many when several do.

use super::*;
use gpui_kit::component::popover::{Popover, PopoverState};

impl Condr {
    /// Nothing for a repository whose `condr.toml` names no run configuration: Edit Run
    /// Configurations, on the Command Palette and in Repository Settings, adds the first.
    pub(in crate::app) fn render_run_widget(
        &self,
        connection: &ServerConnection,
        workspace: &Workspace,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let key = connection.key;
        let workspace_id = workspace.id();
        let settings = self
            .run_settings(key, workspace_id)
            .filter(|settings| !settings.run.is_empty())?;
        let selected = self.selected_run(key, settings)?.clone();
        let tabs = self.run_tabs(key, workspace_id);
        let running: Vec<(String, RunTab)> =
            tabs.into_iter().filter(|(_, tab)| tab.running).collect();
        let selected_runs = running.iter().any(|(name, _)| *name == selected.name);
        let theme = cx.theme();
        let (success, danger, muted) = (theme.success, theme.danger, theme.muted_foreground);
        let can_mutate = connection.can_mutate();

        let owner = cx.weak_entity();
        let open = self.run_menu == Some((key, workspace_id));
        let menu = {
            let owner = owner.clone();
            let entries = settings.run.clone();
            let repository = settings.repository.clone();
            let running = running.clone();
            let picked = selected.name.clone();
            move |_: &mut PopoverState, _: &mut Window, cx: &mut Context<PopoverState>| {
                render_run_menu(
                    &owner,
                    (key, workspace_id),
                    &repository,
                    &entries,
                    &picked,
                    &running,
                    cx,
                )
            }
        };
        let selector = Popover::new("run-menu")
            .anchor(Anchor::TopRight)
            // A menu's padding, as Open in's beside it.
            .p_1()
            .trigger_style(StyleRefinement::default().h_full())
            .open(open)
            .on_open_change({
                let owner = owner.clone();
                move |open, _, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        this.run_menu = open.then_some((key, workspace_id));
                        cx.notify();
                    });
                }
            })
            .trigger(
                Button::new("run-selector")
                    .debug_selector(|| "run-selector".into())
                    .ghost()
                    .small()
                    .h_full()
                    .tooltip(t!("run.widget.choose"))
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                Icon::new(Glyph::SquareTerminal)
                                    .small()
                                    .text_color(if selected_runs { success } else { muted }),
                            )
                            .child(
                                div()
                                    .max_w(rems(10.))
                                    .truncate()
                                    .child(selected.name.clone()),
                            ),
                    )
                    // Kit's caret, the one Open in's split button draws.
                    .dropdown_caret(true),
            )
            .content(menu);

        let rerun = selected_runs && !selected.parallel;
        let starting = self.run_is_starting(key, workspace_id, &selected.name);
        let run_label = if rerun {
            t!("run.widget.rerun", name = selected.name.clone())
        } else {
            t!("run.widget.run", name = selected.name.clone())
        };
        let run = {
            let owner = owner.clone();
            let entry = selected.clone();
            Button::new("run-start")
                .debug_selector(|| "run-start".into())
                .ghost()
                .small()
                .h_full()
                .icon(Icon::new(if rerun { Glyph::RotateCw } else { Glyph::Play }))
                .text_color(success)
                .tooltip(run_label.clone())
                .accessibility_label(run_label)
                .loading(starting)
                .disabled(!can_mutate)
                .on_click(move |_, window, cx| {
                    let entry = entry.clone();
                    let _ = owner.update(cx, |this, cx| {
                        this.run_configuration(key, workspace_id, entry, rerun, window, cx)
                    });
                })
        };

        let stop = (!running.is_empty()).then(|| {
            let several = running.len() > 1;
            let label = match running.as_slice() {
                [(name, _)] => t!("run.widget.stop", name = name.clone()),
                _ => t!("run.widget.stop_several", count = running.len()),
            };
            let button = Button::new("run-stop")
                .debug_selector(|| "run-stop".into())
                .ghost()
                .small()
                .h_full()
                .icon(Icon::new(Glyph::Square))
                .text_color(danger)
                .tooltip(label.clone())
                .accessibility_label(label)
                .disabled(!can_mutate)
                .when(several, |button| {
                    button.child(div().text_xs().child(running.len().to_string()))
                });
            if several {
                let owner = owner.clone();
                let running = running.clone();
                button
                    .dropdown_menu(move |menu, _, _| {
                        let all = running.iter().map(|(_, tab)| *tab).collect::<Vec<_>>();
                        let menu = running.iter().fold(menu, |menu, (name, tab)| {
                            let (owner, tab) = (owner.clone(), *tab);
                            menu.item(
                                PopupMenuItem::new(t!("run.widget.stop", name = name.clone()))
                                    .on_click(move |_, _, cx| {
                                        let _ = owner
                                            .update(cx, |this, cx| this.stop_runs(key, [tab], cx));
                                    }),
                            )
                        });
                        let owner = owner.clone();
                        menu.separator().item(
                            PopupMenuItem::new(t!("run.widget.stop_all")).on_click(
                                move |_, _, cx| {
                                    let all = all.clone();
                                    let _ =
                                        owner.update(cx, |this, cx| this.stop_runs(key, all, cx));
                                },
                            ),
                        )
                    })
                    .into_any_element()
            } else {
                let tabs = running.iter().map(|(_, tab)| *tab).collect::<Vec<_>>();
                button
                    .on_click(move |_, _, cx| {
                        let tabs = tabs.clone();
                        let _ = owner.update(cx, |this, cx| this.stop_runs(key, tabs, cx));
                    })
                    .into_any_element()
            }
        });

        // One bordered control, as Open in's split button beside it: the configuration,
        // then what runs or stops it.
        let theme = cx.theme();
        let control = h_flex()
            .h_6()
            .items_center()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.input)
            .bg(theme.button)
            .child(selector)
            .child(div().w_px().h_full().bg(theme.input))
            .child(run)
            .children(stop);
        Some(
            h_flex()
                .debug_selector(|| "run-widget".into())
                .flex_none()
                .h_full()
                .items_center()
                .pl_2()
                // Inside the title bar an unclaimed press starts a window move on
                // Windows, and the move swallows the click.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(control)
                .into_any_element(),
        )
    }

    /// The Command Palette's Run: the widget's dropdown, or the dialog for a repository
    /// with nothing to run yet.
    pub(in crate::app) fn prompt_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((key, _, workspace_id, _)) = self.presented() else {
            return;
        };
        if self
            .run_settings(key, workspace_id)
            .is_some_and(|settings| !settings.run.is_empty())
        {
            self.run_menu = Some((key, workspace_id));
            cx.notify();
        } else {
            self.open_run_configurations(key, workspace_id, window, cx);
        }
    }
}

/// The dropdown: a row per configuration, picked by a click, run from its ▶ on hover, and,
/// while it runs, run again or stopped from its ⟳ and ■; then Edit Configurations.
fn render_run_menu(
    owner: &WeakEntity<Condr>,
    (key, workspace_id): (ConnectionKey, WorkspaceId),
    repository: &std::path::Path,
    entries: &[RunEntry],
    picked: &str,
    running: &[(String, RunTab)],
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let close = |this: &mut Condr| this.run_menu = None;
    let rows = entries.iter().enumerate().map(|(index, entry)| {
        let tabs: Vec<RunTab> = running
            .iter()
            .filter(|(name, _)| *name == entry.name)
            .map(|(_, tab)| *tab)
            .collect();
        let runs = !tabs.is_empty();
        let group = SharedString::from(format!("run-menu-row-{index}"));
        let selector = format!("run-menu-{}", entry.name);
        let action = |id: &'static str, glyph: Glyph, color: Hsla, label: SharedString| {
            Button::new((id, index))
                .ghost()
                .xsmall()
                .icon(Icon::new(glyph))
                .text_color(color)
                .tooltip(label.clone())
                .accessibility_label(label)
        };
        let run = {
            let (owner, entry) = (owner.clone(), entry.clone());
            let restart = runs && !entry.parallel;
            let (glyph, label) = if restart {
                (
                    Glyph::RotateCw,
                    t!("run.widget.rerun", name = entry.name.clone()),
                )
            } else {
                (Glyph::Play, t!("run.widget.run", name = entry.name.clone()))
            };
            let repository = repository.to_path_buf();
            action("run-menu-start", glyph, theme.success, label.into()).on_click(
                move |_, window, cx| {
                    cx.stop_propagation();
                    let entry = entry.clone();
                    let _ = owner.update(cx, |this, cx| {
                        close(this);
                        this.select_run(key, repository.clone(), entry.name.clone(), cx);
                        this.run_configuration(key, workspace_id, entry, restart, window, cx);
                    });
                },
            )
        };
        let stop = runs.then(|| {
            let owner = owner.clone();
            action(
                "run-menu-stop",
                Glyph::Square,
                theme.danger,
                t!("run.widget.stop", name = entry.name.clone()).into(),
            )
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                let tabs = tabs.clone();
                let _ = owner.update(cx, |this, cx| {
                    close(this);
                    this.stop_runs(key, tabs, cx);
                });
            })
        });
        let pick = {
            let (owner, name) = (owner.clone(), entry.name.clone());
            let repository = repository.to_path_buf();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                let _ = owner.update(cx, |this, cx| {
                    close(this);
                    this.select_run(key, repository.clone(), name.clone(), cx);
                });
            }
        };
        h_flex()
            .id(("run-menu-row", index))
            .debug_selector(move || selector.clone())
            .group(group.clone())
            .w_full()
            .h(rems(1.75))
            .px_2()
            .gap_2()
            .rounded(theme.radius)
            .text_sm()
            .cursor_pointer()
            .when(entry.name == picked, |row| row.bg(theme.list_active))
            .hover(|row| row.bg(theme.list_hover))
            .child(
                Icon::new(Glyph::SquareTerminal)
                    .small()
                    .text_color(if runs {
                        theme.success
                    } else {
                        theme.muted_foreground
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(entry.name.clone()),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_0p5()
                    // A row's own ▶ shows on hover; one that runs always shows ⟳ and ■.
                    .when(!runs, |actions| {
                        actions
                            .invisible()
                            .group_hover(group, |actions| actions.visible())
                    })
                    .child(run)
                    .children(stop),
            )
            .on_click(pick)
    });
    let edit = {
        let owner = owner.clone();
        h_flex()
            .id("run-menu-edit")
            .debug_selector(|| "run-menu-edit".into())
            .w_full()
            .h(rems(1.75))
            .px_2()
            .gap_2()
            .rounded(theme.radius)
            .text_sm()
            .cursor_pointer()
            .hover(|row| row.bg(theme.list_hover))
            .child(
                Icon::new(Glyph::Pencil)
                    .small()
                    .text_color(theme.muted_foreground),
            )
            .child(t!("run.widget.edit"))
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.open_run_configurations(key, workspace_id, window, cx)
                });
            })
    };
    v_flex()
        .debug_selector(|| "run-menu".into())
        .w(rems(16.))
        .gap_0p5()
        .children(rows)
        .child(Separator::horizontal().my_1())
        .child(edit)
        .into_any_element()
}
