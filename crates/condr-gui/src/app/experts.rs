//! The Experts page (ADR 0082): where a Device's Teams are kept. Its row sits under the
//! Tasks row in the main window's sidebar; the page covers the content area as the Ports
//! page does, with the Device in its toolbar, the Teams on the left and a Team's form on
//! the right. It keeps Teams and starts none.

use super::teams::TeamRequest;
use super::*;
use condr_core::{Team, TeamCommand};
use form::TeamField;
use gpui_kit::component::radio::Radio;
use rust_i18n::t;
use std::borrow::Cow;

/// The form of a Team and its Roles.
pub(super) mod form;

pub(in crate::app) use form::TeamForm;

/// What the list has selected.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::app) enum Selected {
    New,
    /// A kept Team, by name.
    Team(String),
}

/// What the page keeps between visits: leaving it drops nothing typed.
#[derive(Default)]
pub(in crate::app) struct ExpertsPage {
    /// The Device whose Teams show; this machine's until another is chosen.
    pub(in crate::app) device: Option<ConnectionKey>,
    pub(in crate::app) selected: Option<Selected>,
    pub(in crate::app) form: Option<TeamForm>,
}

/// The list's width beside the form.
const LIST_WIDTH: Rems = rems(14.);
/// The form's widest, so its lines stay readable on a wide window.
const FORM_WIDTH: Rems = rems(48.);

impl Condr {
    pub(in crate::app) fn toggle_experts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.window_view(window);
        if view.scope != WindowScope::Main {
            return;
        }
        if view.page == ContentPage::Experts {
            self.show_page(ContentPage::Workspace, window, cx);
        } else {
            self.open_experts(window, cx);
        }
    }

    pub(in crate::app) fn open_experts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let device = self
            .experts
            .device
            .filter(|key| self.connection(*key).is_some())
            .or_else(|| self.connections.first().map(|connection| connection.key));
        self.experts.device = device;
        if let Some(key) = device {
            self.list_teams(key);
            self.ask_task_agents(key);
        }
        self.show_page(ContentPage::Experts, window, cx);
    }

    pub(in crate::app) fn list_teams(&mut self, key: ConnectionKey) {
        if let Some(connection) = self.connection_mut(key) {
            connection.send_team(TeamCommand::List, TeamRequest::List);
        }
    }

    fn choose_experts_device(
        &mut self,
        key: ConnectionKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_team_form(
            Box::new(move |this, _, cx| {
                this.experts.device = Some(key);
                this.experts.selected = None;
                this.experts.form = None;
                this.list_teams(key);
                this.ask_task_agents(key);
                cx.notify();
            }),
            window,
            cx,
        );
    }

    pub(in crate::app) fn select_team(
        &mut self,
        selected: Selected,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.experts.selected.as_ref() == Some(&selected) && self.experts.form.is_some() {
            return;
        }
        self.leave_team_form(
            Box::new(move |this, window, cx| {
                let Some(key) = this.experts.device else {
                    return;
                };
                this.experts.form = match &selected {
                    Selected::New => Some(TeamForm::new(key, None, window, cx)),
                    Selected::Team(name) => {
                        if let Some(connection) = this.connection_mut(key) {
                            connection.send_team(
                                TeamCommand::Get { team: name.clone() },
                                TeamRequest::Get(name.clone()),
                            );
                        }
                        None
                    }
                };
                this.experts.selected = Some(selected);
                cx.notify();
            }),
            window,
            cx,
        );
    }

    /// The Team the list selected arrived whole: its form opens in the main window.
    pub(in crate::app) fn team_fetched(
        &mut self,
        key: ConnectionKey,
        name: &str,
        team: Team,
        cx: &mut Context<Self>,
    ) {
        if self.experts.device != Some(key)
            || self.experts.selected != Some(Selected::Team(name.to_owned()))
            || self.experts.form.is_some()
        {
            return;
        }
        self.in_window(self.main_window(), cx, move |this, window, cx| {
            this.experts.form = Some(TeamForm::new(key, Some(&team), window, cx));
            cx.notify();
        });
    }

    /// The sidebar rows above everything: Search, then in the main window Tasks and
    /// Experts (ADR 0091).
    pub(in crate::app) fn render_page_entries(
        &self,
        page: ContentPage,
        main: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        let experts = main.then(|| {
            h_flex()
                .id("sidebar-experts")
                .debug_selector(|| "sidebar-experts".into())
                .h_8()
                .w_full()
                .px_2()
                .gap_2()
                .items_center()
                .rounded(cx.theme().radius)
                .text_sm()
                .font_semibold()
                .map(|this| super::list_row::row_highlight(this, page == ContentPage::Experts, cx))
                .child(Icon::new(Glyph::Users).size_4())
                .child(div().flex_1().child(t!("experts.title").into_owned()))
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| this.toggle_experts(window, cx));
                })
        });
        v_flex()
            .flex_1()
            .gap_2()
            .child(
                v_flex()
                    .gap_px()
                    .child(self.render_search_entry(cx))
                    .when(main, |this| {
                        this.child(self.render_tasks_entry(page == ContentPage::Tasks, cx))
                    })
                    .children(experts),
            )
            .child(Separator::horizontal().color(cx.theme().sidebar_border))
            .into_any_element()
    }

    /// The Experts icon under the Tasks icon in the collapsed sidebar.
    pub(in crate::app) fn render_collapsed_experts_entry(
        &self,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        Button::new("collapsed-experts")
            .debug_selector(|| "collapsed-experts".into())
            .ghost()
            .small()
            .icon(Icon::new(Glyph::Users))
            .selected(active)
            .tooltip_with_action(t!("experts.title"), &ToggleExperts, Some(SHORTCUT_CONTEXT))
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| this.toggle_experts(window, cx));
            })
            .into_any_element()
    }

    /// The title bar's slot where a Workspace's Tab strip would be.
    pub(in crate::app) fn render_experts_title(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .gap_2()
            .items_center()
            .px_2()
            .child(Icon::new(Glyph::Users).size_4())
            .child(div().text_sm().child(t!("experts.title")))
            .text_color(cx.theme().foreground)
            .into_any_element()
    }

    pub(in crate::app) fn render_experts_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let owner = cx.weak_entity();
        let device = self.experts.device.and_then(|key| self.connection(key));
        let devices: Vec<(ConnectionKey, String, bool, bool)> = self
            .connections
            .iter()
            .map(|connection| {
                (
                    connection.key,
                    connection.label.clone(),
                    connection.status == ConnectionStatus::Connected,
                    connection.device_teams.unsupported,
                )
            })
            .collect();
        let chosen = self.experts.device;
        let device_owner = owner.clone();
        let device_menu = Button::new("experts-device")
            .debug_selector(|| "experts-device".into())
            .outline()
            .small()
            .label(
                device
                    .map(|connection| connection.label.clone())
                    .unwrap_or_default(),
            )
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                devices
                    .iter()
                    .fold(menu, |menu, (key, label, connected, unsupported)| {
                        let (owner, key) = (device_owner.clone(), *key);
                        let label = if *unsupported {
                            t!("experts.update_server", device = label).into_owned()
                        } else if !connected {
                            t!("experts.disconnected", device = label).into_owned()
                        } else {
                            label.clone()
                        };
                        menu.item(
                            PopupMenuItem::new(label)
                                .checked(Some(key) == chosen)
                                .disabled(!*connected || *unsupported)
                                .on_click(move |_, window, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.choose_experts_device(key, window, cx)
                                    });
                                }),
                        )
                    })
            });
        let close_owner = owner.clone();
        let header = h_flex()
            .w_full()
            .items_center()
            .gap_3()
            .px_5()
            .py_3()
            .child(div().text_lg().child(t!("experts.title")))
            .child(device_menu)
            .child(div().flex_1())
            .child(
                Button::new("close-experts")
                    .debug_selector(|| "close-experts".into())
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .tooltip(t!("experts.back_to_workspace"))
                    .on_click(move |_, window, cx| {
                        let _ = close_owner.update(cx, |this, cx| {
                            this.show_page(ContentPage::Workspace, window, cx)
                        });
                    }),
            );
        let body = match device {
            Some(connection) if connection.device_teams.unsupported => div()
                .p_5()
                .text_sm()
                .text_color(muted)
                .child(t!(
                    "experts.update_server",
                    device = connection.label.clone()
                ))
                .into_any_element(),
            Some(connection) => h_flex()
                .flex_1()
                .min_h_0()
                .items_start()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(self.render_team_list(connection, cx))
                .child(self.render_team_detail(connection, cx))
                .into_any_element(),
            None => div()
                .p_5()
                .text_sm()
                .text_color(muted)
                .child(t!("experts.no_device"))
                .into_any_element(),
        };
        v_flex()
            .debug_selector(|| "experts-page".into())
            .size_full()
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn render_team_list(
        &self,
        connection: &ServerConnection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let row = |id: SharedString,
                   label: String,
                   agents: Vec<AgentKind>,
                   selected: Selected,
                   cx: &mut Context<Self>| {
            let owner = cx.weak_entity();
            let active = self.experts.selected.as_ref() == Some(&selected);
            let marks = h_flex().flex_none().gap_0p5().children(
                agents
                    .into_iter()
                    .map(|agent| super::icons::agent_mark(agent, muted).size_3p5()),
            );
            h_flex()
                .id(id.clone())
                .debug_selector(move || id.to_string())
                .h_8()
                .w_full()
                .px_2()
                .items_center()
                .rounded(cx.theme().radius)
                .text_sm()
                .map(|this| super::list_row::row_highlight(this, active, cx))
                .gap_2()
                .child(div().flex_1().min_w_0().truncate().child(label))
                .child(marks)
                .on_click(move |_, window, cx| {
                    let selected = selected.clone();
                    let _ = owner.update(cx, |this, cx| this.select_team(selected, window, cx));
                })
        };
        let mut list = v_flex()
            .id("team-list")
            .w(LIST_WIDTH)
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .gap_1()
            .p_2()
            .child(row(
                "team-new".into(),
                t!("experts.new_team").into_owned(),
                Vec::new(),
                Selected::New,
                cx,
            ))
            .child(Separator::horizontal().color(cx.theme().border));
        match &connection.device_teams.listed {
            None => {
                list = list.child(
                    div()
                        .p_2()
                        .text_sm()
                        .text_color(muted)
                        .child(t!("experts.loading")),
                )
            }
            Some(teams) if teams.is_empty() => {
                list = list.child(
                    div()
                        .p_2()
                        .text_sm()
                        .text_color(muted)
                        .child(t!("experts.no_teams")),
                )
            }
            Some(teams) => {
                for team in teams {
                    // Each Agent the Team's Roles name, once, the Leader's first.
                    let mut agents = Vec::new();
                    for role in team
                        .roles
                        .iter()
                        .filter(|role| role.leader)
                        .chain(team.roles.iter().filter(|role| !role.leader))
                    {
                        if !agents.contains(&role.agent) {
                            agents.push(role.agent);
                        }
                    }
                    list = list.child(row(
                        format!("team-{}", team.name).into(),
                        team.name.clone(),
                        agents,
                        Selected::Team(team.name.clone()),
                        cx,
                    ));
                }
            }
        }
        list.into_any_element()
    }

    fn render_team_detail(
        &self,
        connection: &ServerConnection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let detail = v_flex().flex_1().min_w_0().h_full();
        let Some(form) = self
            .experts
            .form
            .as_ref()
            .filter(|form| form.key == connection.key)
        else {
            let hint = match self.experts.selected {
                Some(Selected::Team(_)) => t!("experts.loading"),
                _ => t!("experts.choose"),
            };
            return detail
                .child(div().p_4().text_sm().text_color(muted).child(hint))
                .into_any_element();
        };
        let label =
            |text: Cow<'static, str>| div().text_xs().font_semibold().child(text.into_owned());
        let available = connection.device_tasks.available.as_deref();
        let roles = (0..form.roles.len())
            .map(|index| self.render_role_form(form, index, available, cx))
            .collect::<Vec<_>>();
        let save_owner = cx.weak_entity();
        let delete_owner = cx.weak_entity();
        let add_owner = cx.weak_entity();
        let changed = form.changed(cx);
        let field_error = |field| super::dialogs::field_error(form.error_for(field), cx);
        let buttons = h_flex()
            .debug_selector(|| "team-form-buttons".into())
            .flex_none()
            .w_full()
            .max_w(FORM_WIDTH)
            .gap_2()
            .items_center()
            .px_4()
            .py_3()
            .child(
                Button::new("team-form-save")
                    .debug_selector(|| "team-form-save".into())
                    .primary()
                    .small()
                    .label(t!("experts.form.save"))
                    .disabled(form.saving || !changed)
                    .on_click(move |_, _, cx| {
                        let _ = save_owner.update(cx, |this, cx| this.save_team_form(cx));
                    }),
            )
            .child(div().flex_1())
            .when(form.id.is_some(), |this| {
                this.child(
                    Button::new("team-form-delete")
                        .debug_selector(|| "team-form-delete".into())
                        .danger()
                        .small()
                        .label(t!("experts.form.delete"))
                        .on_click(move |_, window, cx| {
                            let _ = delete_owner
                                .update(cx, |this, cx| this.delete_team_form(window, cx));
                        }),
                )
            });
        let fields = v_flex()
            .debug_selector(|| "team-form".into())
            .w_full()
            .max_w(FORM_WIDTH)
            .gap_3()
            .p_4()
            .child(label(t!("experts.form.name")))
            .child(
                div()
                    .debug_selector(|| "team-form-name".into())
                    .child(Input::new(&form.name).small()),
            )
            .children(field_error(TeamField::Name))
            .child(label(t!("experts.form.description")))
            .child(Input::new(&form.description).small())
            .child(label(t!("experts.form.max_members")))
            .child(
                div()
                    .debug_selector(|| "team-form-max-members".into())
                    .w(rems(6.))
                    .child(Input::new(&form.max_members).small()),
            )
            .children(field_error(TeamField::MaxMembers))
            .child(label(t!("experts.form.roles")))
            .children(roles)
            .child(
                Button::new("team-role-add")
                    .debug_selector(|| "team-role-add".into())
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .label(t!("experts.role.add"))
                    .disabled(form.roles.len() >= condr_core::MAX_TEAM_ROLES)
                    .on_click(move |_, window, cx| {
                        let _ = add_owner.update(cx, |this, cx| this.add_team_role(window, cx));
                    }),
            )
            .children(field_error(TeamField::Form));
        detail
            .child(
                div()
                    .id("team-detail")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(fields),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(buttons),
            )
            .into_any_element()
    }
}
