//! The Experts page (ADR 0082): where a Device's Teams are kept and started. Its row sits
//! under the Tasks row in the main window's sidebar; the page covers the content area as
//! the Ports page does. It opens on the Device's Teams as cards above the templates; a card
//! shows its Team read-only, with Start, and Edit turns the same page into its form.

use super::teams::TeamPurpose;
use super::*;
use crate::widgets::device_menu::{DeviceMenu, DeviceMenuRow};
use crate::widgets::pages::{CARDS_WIDTH, card_grid, centered, page_toolbar};
use condr_core::protocol::{ChatOfferQuery, ChatRequest, Failure, TeamRequest};
use condr_core::{Role, RoleSettings, Team, can_join_team};
use rust_i18n::t;
use std::borrow::Cow;

/// The form of a Team and its Roles.
pub(super) mod form;
/// The model and the mode of a Role.
mod settings;
/// Start: the Workspace a Team starts in.
mod start;

pub(in crate::app) use form::TeamForm;
pub(in crate::app) use settings::AgentOffers;
pub(in crate::app) use start::StartForm;

/// What the page shows in place of its cards.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::app) enum Shown {
    /// A kept Team, by name.
    Team(String),
    /// The template, read-only.
    Template,
    /// A Team not kept yet, in its form.
    New,
}

/// What the page keeps between visits: leaving it drops nothing typed.
#[derive(Default)]
pub(in crate::app) struct ExpertsPage {
    /// The Device whose Teams show; this machine's until another is chosen.
    pub(in crate::app) device: Option<ConnectionKey>,
    /// `None`: the cards.
    pub(in crate::app) shown: Option<Shown>,
    /// The shown Team whole, prompts included; `None` while it is fetched.
    pub(in crate::app) team: Option<Team>,
    /// The form, while the shown Team is edited or a new one made.
    pub(in crate::app) form: Option<TeamForm>,
    /// The Roles whose prompt shows whole.
    pub(in crate::app) unfolded: HashSet<String>,
    /// Start's dialog, while it is open.
    pub(in crate::app) start: Option<StartForm>,
    /// A card's Edit: the shown Team opens in its form once it arrives.
    pub(in crate::app) edit_when_fetched: bool,
}

/// A Team's widest, read-only or in its form.
const PAGE_WIDTH: Rems = rems(56.);
/// A prompt longer than this, or than three lines, folds.
const FOLDED_PROMPT_BYTES: usize = 240;

/// The Team the template makes: a lead who splits the work, and devs, a reviewer and a
/// tester, the writers and the checkers on different Agents.
pub(in crate::app) fn template() -> Team {
    let role = |name: &str, agent, description: Cow<str>, prompt: Cow<str>, leader| Role {
        name: name.into(),
        agent,
        description: description.into_owned(),
        prompt: prompt.into_owned(),
        leader,
        settings: RoleSettings::default(),
    };
    Team {
        id: None,
        name: t!("experts.template.name").into_owned(),
        description: t!("experts.template.description").into_owned(),
        max_members: condr_core::DEFAULT_TEAM_MEMBERS,
        roles: vec![
            role(
                "lead",
                AgentKind::Claude,
                t!("experts.template.lead.description"),
                t!("experts.template.lead.prompt"),
                true,
            ),
            role(
                "dev",
                AgentKind::Codex,
                t!("experts.template.dev.description"),
                t!("experts.template.dev.prompt"),
                false,
            ),
            role(
                "review",
                AgentKind::Claude,
                t!("experts.template.review.description"),
                t!("experts.template.review.prompt"),
                false,
            ),
            role(
                "test",
                AgentKind::Codex,
                t!("experts.template.test.description"),
                t!("experts.template.test.prompt"),
                false,
            ),
        ],
    }
}

/// A press that a card's own button takes, so the card under it is not clicked too.
fn stop(_: &MouseDownEvent, _: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}

/// The Leader first, then the other Roles in their order.
fn leader_first(team: &Team) -> impl Iterator<Item = &Role> {
    let roles = || team.roles.iter();
    roles()
        .filter(|role| role.leader)
        .chain(roles().filter(|role| !role.leader))
}

/// The crown and "Leader" beside the Leader Role.
fn leader_badge(cx: &App) -> Div {
    h_flex()
        .flex_none()
        .gap_1()
        .items_center()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(Glyph::Crown).size_3())
        .child(t!("experts.role.leader").into_owned())
}

/// A Role on a card: its Agent's mark and its name, the Leader's with a crown.
fn role_pill(role: &Role, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .flex_none()
        .gap_1()
        .items_center()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(theme.secondary)
        .text_xs()
        .text_color(theme.secondary_foreground)
        .child(crate::widgets::icons::agent_mark(role.agent, theme.muted_foreground).size_3p5())
        .child(role.name.clone())
        .when(role.leader, |this| {
            this.child(
                Icon::new(Glyph::Crown)
                    .size_3()
                    .text_color(theme.muted_foreground),
            )
        })
}

/// What stands for a Team on its card and in the toolbar.
pub(in crate::app) enum TeamAvatar<'a> {
    /// Its name's initial on a color its name picks, as a Workspace's avatar is.
    Team(&'a str),
    Template,
    New,
}

impl TeamAvatar<'_> {
    pub(in crate::app) fn render(self, large: bool, cx: &App) -> Div {
        let theme = cx.theme();
        let tile = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius)
            .map(|this| {
                if large {
                    this.size_10().text_lg()
                } else {
                    this.size_7().text_sm()
                }
            });
        match self {
            Self::Team(name) => tile
                .bg(crate::widgets::avatar::identity_color(name))
                .text_color(gpui_kit::white())
                .font_semibold()
                .child(crate::widgets::avatar::avatar_initial(name)),
            Self::Template | Self::New => {
                let glyph = match self {
                    Self::Template => Glyph::Sparkles,
                    _ => Glyph::UserRoundGroup,
                };
                tile.bg(theme.secondary)
                    .text_color(theme.secondary_foreground)
                    .child(
                        Icon::new(glyph)
                            .map(|icon| if large { icon.size_5() } else { icon.size_4() }),
                    )
            }
        }
    }
}

/// Why a Team cannot start.
fn unfit_line(why: String, cx: &App) -> Div {
    div().text_sm().text_color(cx.theme().danger).child(why)
}

/// A line of muted text where the page has nothing else to show.
fn note(text: Cow<'static, str>, cx: &App) -> AnyElement {
    div()
        .p_5()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into_owned())
        .into_any_element()
}

/// Why `team` cannot start on the Device of `connection`.
pub(in crate::app) fn no_start(team: &Team, connection: &ServerConnection) -> Option<String> {
    if !connection.groups.supported {
        return Some(t!("experts.start.update_server", device = connection.label).into());
    }
    let role = team.roles.iter().find(|role| !can_join_team(role.agent))?;
    let agent = role.agent.label();
    Some(t!("experts.start.no_chat", role = role.name, agent = agent).into())
}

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
            self.ask_chat_agents(key);
        }
        self.show_page(ContentPage::Experts, window, cx);
    }

    pub(in crate::app) fn list_teams(&mut self, key: ConnectionKey) {
        if let Some(connection) = self.connection_mut(key) {
            connection.device_teams.list(&mut connection.outbox);
        }
    }

    /// The Device the page shows is gone: the page shows another, as opening it would,
    /// and drops what it showed of the gone one.
    pub(in crate::app) fn forget_experts_device(&mut self, key: ConnectionKey) {
        if self.experts.device != Some(key) {
            return;
        }
        self.experts = ExpertsPage {
            device: self.connections.first().map(|connection| connection.key),
            ..ExpertsPage::default()
        };
        if let Some(key) = self.experts.device {
            self.list_teams(key);
            self.ask_chat_agents(key);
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
                this.experts.shown = None;
                this.experts.team = None;
                this.experts.form = None;
                this.list_teams(key);
                this.ask_chat_agents(key);
                cx.notify();
            }),
            window,
            cx,
        );
    }

    /// Shows the cards (`None`), a Team or the template, once the open form may go.
    pub(in crate::app) fn show_experts(
        &mut self,
        shown: Option<Shown>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_team_form(
            Box::new(move |this, _, cx| {
                let Some(key) = this.experts.device else {
                    return;
                };
                this.experts.form = None;
                this.experts.unfolded.clear();
                this.experts.edit_when_fetched = false;
                this.experts.team = match &shown {
                    Some(Shown::Team(name)) => {
                        if let Some(connection) = this.connection_mut(key) {
                            connection.device_teams.send(
                                &mut connection.outbox,
                                TeamRequest::GetTeam(name.clone()),
                                TeamPurpose::Get(name.clone()),
                            );
                        }
                        None
                    }
                    Some(Shown::Template) => Some(template()),
                    Some(Shown::New) | None => None,
                };
                this.experts.shown = shown;
                cx.notify();
            }),
            window,
            cx,
        );
    }

    /// A new Team's form, blank or filled from the template.
    pub(in crate::app) fn new_team(
        &mut self,
        from_template: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_team_form(
            Box::new(move |this, window, cx| {
                let Some(key) = this.experts.device else {
                    return;
                };
                let team = if from_template {
                    template()
                } else {
                    form::blank(form::first_agent(this.connection(key)))
                };
                this.experts.form = Some(TeamForm::new(key, &team, window, cx));
                this.experts.team = None;
                this.experts.shown = Some(Shown::New);
                this.ask_role_offers();
                cx.notify();
            }),
            window,
            cx,
        );
    }

    /// A card's Edit: the Team, in its form as soon as it arrives whole.
    fn edit_team_named(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.show_experts(Some(Shown::Team(name.clone())), window, cx);
        // Shown at once unless the open form asked first; Edit is then forgotten.
        if self.experts.shown == Some(Shown::Team(name)) && self.experts.form.is_none() {
            self.experts.edit_when_fetched = true;
        }
    }

    /// Edit: the shown Team's form in place of it.
    pub(in crate::app) fn edit_team(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(key), Some(team)) = (self.experts.device, self.experts.team.clone()) else {
            return;
        };
        self.experts.form = Some(TeamForm::new(key, &team, window, cx));
        self.ask_role_offers();
        cx.notify();
    }

    /// The Team the page shows arrived whole.
    pub(in crate::app) fn team_fetched(
        &mut self,
        key: ConnectionKey,
        name: &str,
        team: Team,
        cx: &mut Context<Self>,
    ) {
        if self.experts.device != Some(key)
            || self.experts.shown != Some(Shown::Team(name.to_owned()))
            || self.experts.team.is_some()
        {
            return;
        }
        self.experts.team = Some(team);
        if std::mem::take(&mut self.experts.edit_when_fetched) {
            self.in_window(self.main_window(), cx, |this, window, cx| {
                this.edit_team(window, cx)
            });
        }
        cx.notify();
    }

    /// The Team the page asked for is gone, deleted from another Client: back to the cards.
    pub(in crate::app) fn team_missing(
        &mut self,
        key: ConnectionKey,
        name: &str,
        error: condr_core::protocol::Failure,
        cx: &mut Context<Self>,
    ) {
        if self.experts.device == Some(key)
            && self.experts.shown == Some(Shown::Team(name.to_owned()))
        {
            self.experts.shown = None;
            self.list_teams(key);
        }
        self.report_error(t!("experts.request_failed", error = error.message), cx);
        cx.notify();
    }

    /// The sidebar rows above everything: Search, then in the main window Tasks and
    /// Experts (ADR 0091), then Forward Ports (ADR 0094), less those Settings > Sidebar
    /// hides; none when it hides all.
    pub(in crate::app) fn render_page_entries(
        &self,
        view: &WindowView,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (page, main) = (view.page, view.scope == WindowScope::Main);
        let shown = self.sidebar_entries;
        let tasks = main && shown.tasks;
        let experts = main && shown.experts;
        let ports = shown.ports && self.shows_ports(view.scope);
        if !(shown.search || tasks || experts || ports) {
            return None;
        }
        let owner = cx.weak_entity();
        let experts = experts.then(|| {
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
                .map(|this| {
                    crate::widgets::list_row::row_highlight(this, page == ContentPage::Experts, cx)
                })
                .child(Icon::new(Glyph::UserRoundGroup).size_4())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(t!("experts.title").into_owned()),
                )
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| this.toggle_experts(window, cx));
                })
        });
        let entries = v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(
                v_flex()
                    .gap_px()
                    .when(shown.search, |this| {
                        this.child(self.render_search_entry(cx))
                    })
                    .when(tasks, |this| {
                        this.child(self.render_tasks_entry(page == ContentPage::Tasks, cx))
                    })
                    .children(experts)
                    .when(ports, |this| this.child(self.render_ports_entry(view, cx))),
            )
            .child(Separator::horizontal().color(cx.theme().sidebar_border));
        Some(entries.into_any_element())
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
            .icon(Icon::new(Glyph::UserRoundGroup))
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
            .child(Icon::new(Glyph::UserRoundGroup).size_4())
            .child(div().text_sm().child(t!("experts.title")))
            .text_color(cx.theme().foreground)
            .into_any_element()
    }

    pub(in crate::app) fn render_experts_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let device = self.experts.device.and_then(|key| self.connection(key));
        let body = match device {
            Some(connection) if connection.device_teams.unsupported => note(
                t!("experts.update_server", device = connection.label.clone()),
                cx,
            ),
            Some(connection) => match (&self.experts.form, &self.experts.shown) {
                (Some(form), _) if form.key == connection.key => {
                    self.render_team_form(form, connection, cx)
                }
                (_, Some(Shown::Team(_) | Shown::Template)) => {
                    self.render_team_detail(connection, cx)
                }
                _ => self.render_experts_home(connection, cx),
            },
            None => note(t!("experts.no_device"), cx),
        };
        v_flex()
            .debug_selector(|| "experts-page".into())
            .size_full()
            .child(self.render_experts_header(device, cx))
            .child(body)
            .into_any_element()
    }

    /// The page's toolbar: back to the cards and what it shows, or the Device on the cards
    /// when there is more than one, and the actions on what it shows (ADR 0094).
    fn render_experts_header(
        &self,
        device: Option<&ServerConnection>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        let shown = self.experts.shown.clone();
        let editing = self.experts.form.is_some();
        let back = shown.is_some().then(|| {
            let owner = owner.clone();
            Button::new("experts-back")
                .debug_selector(|| "experts-back".into())
                .ghost()
                .icon(Icon::new(Glyph::ArrowLeft))
                .tooltip(t!("experts.back"))
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| this.show_experts(None, window, cx));
                })
        });
        // Shown with a single Device too, as Tasks' and Forward Ports' menus are (ADR 0094).
        let device_menu = (shown.is_none() && !self.connections.is_empty())
            .then(|| self.render_experts_device_menu(device, cx));
        let actions: Vec<AnyElement> = match (&shown, editing) {
            (None, _) => {
                let owner = owner.clone();
                vec![
                    Button::new("team-new")
                        .debug_selector(|| "team-new".into())
                        .primary()
                        .icon(IconName::Plus)
                        .label(t!("experts.new_team"))
                        .disabled(device.is_none_or(|device| device.device_teams.unsupported))
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| this.new_team(false, window, cx));
                        })
                        .into_any_element(),
                ]
            }
            (Some(Shown::Team(name)), false) => {
                let loaded = self.experts.team.is_some();
                let fit = self.experts.team.as_ref().zip(device);
                let fit = fit.is_some_and(|(team, device)| no_start(team, device).is_none());
                let (start, edit, delete) = (owner.clone(), owner.clone(), owner.clone());
                let (name, delete_name) = (name.clone(), name.clone());
                vec![
                    Button::new("experts-start")
                        .debug_selector(|| "experts-start".into())
                        .primary()
                        .icon(Icon::new(Glyph::Play))
                        .label(t!("experts.start.button"))
                        .disabled(!fit)
                        .on_click(move |_, window, cx| {
                            let name = name.clone();
                            let _ =
                                start.update(cx, |this, cx| this.open_start_team(name, window, cx));
                        })
                        .into_any_element(),
                    Button::new("experts-edit")
                        .debug_selector(|| "experts-edit".into())
                        .outline()
                        .label(t!("experts.edit"))
                        .disabled(!loaded)
                        .on_click(move |_, window, cx| {
                            let _ = edit.update(cx, |this, cx| this.edit_team(window, cx));
                        })
                        .into_any_element(),
                    Button::new("experts-more")
                        .debug_selector(|| "experts-more".into())
                        .ghost()
                        .icon(Icon::new(Glyph::Ellipsis))
                        .tooltip(t!("experts.more"))
                        .dropdown_menu(move |menu, _, _| {
                            let (delete, name) = (delete.clone(), delete_name.clone());
                            menu.item(PopupMenuItem::new(t!("experts.form.delete")).on_click(
                                move |_, window, cx| {
                                    let name = name.clone();
                                    let _ = delete
                                        .update(cx, |this, cx| this.delete_team(name, window, cx));
                                },
                            ))
                        })
                        .into_any_element(),
                ]
            }
            (Some(Shown::Template), false) => {
                let owner = owner.clone();
                vec![
                    Button::new("experts-use-template")
                        .debug_selector(|| "experts-use-template".into())
                        .primary()
                        .label(t!("experts.template.use"))
                        .on_click(move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| this.new_team(true, window, cx));
                        })
                        .into_any_element(),
                ]
            }
            _ => Vec::new(),
        };
        // A Team, the template or a new one: its avatar and name beside the way back.
        let heading = shown.map(|shown| {
            let (avatar, title) = match shown {
                Shown::Team(name) => (
                    self.experts
                        .team
                        .as_ref()
                        .map(|team| TeamAvatar::Team(&team.name)),
                    name,
                ),
                Shown::Template => (
                    Some(TeamAvatar::Template),
                    t!("experts.template.name").into_owned(),
                ),
                Shown::New => (
                    Some(TeamAvatar::New),
                    t!("experts.form.new_team").into_owned(),
                ),
            };
            h_flex()
                .min_w_0()
                .gap_2()
                .items_center()
                .children(avatar.map(|avatar| avatar.render(false, cx)))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_base()
                        .font_semibold()
                        .child(title),
                )
        });
        page_toolbar(
            h_flex()
                .min_w_0()
                .gap_2()
                .items_center()
                .children(back)
                .children(heading)
                .children(device_menu),
            h_flex().gap_2().children(actions),
            cx,
        )
        .debug_selector(|| "experts-toolbar".into())
        .into_any_element()
    }

    /// Each Device; a Team is kept on one Device, so there is no All Devices, and the page
    /// lists one Device's Teams, so there are no counts. A Device not connected, or whose
    /// Server keeps no Teams, cannot be chosen.
    fn render_experts_device_menu(
        &self,
        device: Option<&ServerConnection>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = self
            .connections
            .iter()
            .map(|connection| {
                let unsupported = connection.device_teams.unsupported;
                let name = if unsupported {
                    t!("experts.update_server", device = connection.label).into_owned()
                } else {
                    connection.label.clone()
                };
                DeviceMenuRow {
                    kind: connection.menu_row(),
                    name: name.into(),
                    count: None,
                    selected: Some(connection.key) == self.experts.device,
                    enabled: connection.status == ConnectionStatus::Connected && !unsupported,
                    key: connection.key,
                }
            })
            .collect();
        let label = device
            .map(|connection| connection.label.clone())
            .unwrap_or_default();
        let owner = cx.weak_entity();
        DeviceMenu::new(
            "experts-device",
            label,
            vec![rows],
            move |key, window, cx| {
                let _ = owner.update(cx, |this, cx| this.choose_experts_device(key, window, cx));
            },
        )
        .into_any_element()
    }

    /// The Device's Teams as cards, then the templates.
    fn render_experts_home(
        &self,
        connection: &ServerConnection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let section = |title: Cow<'static, str>| {
            div()
                .text_sm()
                .font_semibold()
                .text_color(muted)
                .child(title)
        };
        let teams = match &connection.device_teams.listed {
            None => div()
                .text_sm()
                .text_color(muted)
                .child(t!("experts.loading"))
                .into_any_element(),
            Some(teams) if teams.is_empty() => div()
                .debug_selector(|| "experts-empty".into())
                .text_sm()
                .text_color(muted)
                .child(t!("experts.no_teams"))
                .into_any_element(),
            Some(teams) => card_grid()
                .children(
                    teams
                        .iter()
                        .map(|team| self.render_team_card(team, Some(connection), cx)),
                )
                .into_any_element(),
        };
        div()
            .id("experts-home")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(centered(
                CARDS_WIDTH,
                v_flex()
                    .w_full()
                    .py_6()
                    .gap_8()
                    .child(
                        v_flex()
                            .gap_3()
                            .child(section(t!("experts.mine")))
                            .child(teams),
                    )
                    .child(
                        v_flex()
                            .gap_3()
                            .child(section(t!("experts.templates")))
                            .child(card_grid().child(self.render_team_card(&template(), None, cx))),
                    ),
            ))
            .into_any_element()
    }

    /// The card of a Team of the Device of `connection`, or the template's without one: its
    /// name, description and Roles, and what it does; the card itself shows the Team.
    fn render_team_card(
        &self,
        team: &Team,
        connection: Option<&ServerConnection>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_template = connection.is_none();
        let unfit = connection.and_then(|connection| no_start(team, connection));
        let owner = cx.weak_entity();
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let (id, shown): (SharedString, _) = if is_template {
            ("template-card".into(), Shown::Template)
        } else {
            (
                format!("team-{}", team.name).into(),
                Shown::Team(team.name.clone()),
            )
        };
        let roles = h_flex()
            .flex_wrap()
            .gap_1p5()
            .children(leader_first(team).map(|role| role_pill(role, cx)));
        let (more, actions) = if is_template {
            let owner = owner.clone();
            let use_template = h_flex().child(
                Button::new("template-use")
                    .debug_selector(|| "template-use".into())
                    .outline()
                    .label(t!("experts.template.use"))
                    .on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| this.new_team(true, window, cx));
                    }),
            );
            (None, use_template)
        } else {
            let more_id = format!("team-more-{}", team.name);
            let start_id = format!("team-start-{}", team.name);
            let (menu_owner, start_owner) = (owner.clone(), owner.clone());
            let (menu_name, start_name) = (team.name.clone(), team.name.clone());
            let more = Button::new(SharedString::from(more_id.clone()))
                .debug_selector(move || more_id.clone())
                .ghost()
                .icon(Icon::new(Glyph::Ellipsis))
                .tooltip(t!("experts.more"))
                .dropdown_menu(move |menu, _, _| {
                    let (edit, delete) = (menu_owner.clone(), menu_owner.clone());
                    let (edit_name, delete_name) = (menu_name.clone(), menu_name.clone());
                    menu.item(PopupMenuItem::new(t!("experts.edit")).on_click(
                        move |_, window, cx| {
                            let name = edit_name.clone();
                            let _ =
                                edit.update(cx, |this, cx| this.edit_team_named(name, window, cx));
                        },
                    ))
                    .separator()
                    .item(
                        PopupMenuItem::new(t!("experts.form.delete")).on_click(
                            move |_, window, cx| {
                                let name = delete_name.clone();
                                let _ = delete
                                    .update(cx, |this, cx| this.delete_team(name, window, cx));
                            },
                        ),
                    )
                });
            let start = Button::new(SharedString::from(start_id.clone()))
                .debug_selector(move || start_id.clone())
                .outline()
                .icon(Icon::new(Glyph::Play))
                .label(t!("experts.start.button"))
                .disabled(unfit.is_some())
                .on_click(move |_, window, cx| {
                    let name = start_name.clone();
                    let _ =
                        start_owner.update(cx, |this, cx| this.open_start_team(name, window, cx));
                });
            (Some(more), h_flex().child(start))
        };
        // A Team without a description says what its Leader does.
        let description = match team.leader() {
            Some(leader) if team.description.is_empty() => leader.description.clone(),
            _ => team.description.clone(),
        };
        let avatar = if is_template {
            TeamAvatar::Template
        } else {
            TeamAvatar::Team(&team.name)
        };
        let (hover, group_box) = (theme.input, theme.group_box);
        let debug = id.to_string();
        v_flex()
            .id(id)
            .debug_selector(move || debug.clone())
            .min_w_0()
            .gap_3()
            .p_4()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(group_box)
            .hover(move |this| this.border_color(hover))
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                let shown = shown.clone();
                let _ = owner.update(cx, |this, cx| this.show_experts(Some(shown), window, cx));
            })
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(avatar.render(true, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_base()
                            .font_semibold()
                            .child(team.name.clone()),
                    )
                    // The card's own buttons do not show the Team as well.
                    .children(
                        more.map(|more| div().on_mouse_down(MouseButton::Left, stop).child(more)),
                    ),
            )
            .child(
                // Two lines kept even when shorter, so the cards' Roles line up.
                div()
                    .w_full()
                    .h(rems(2.5))
                    .text_sm()
                    .text_color(muted)
                    .line_clamp(2)
                    .text_ellipsis()
                    .child(description),
            )
            .child(roles)
            .children(unfit.map(|why| unfit_line(why, cx)))
            .child(div().flex_1())
            .child(
                h_flex()
                    .justify_end()
                    .child(actions.on_mouse_down(MouseButton::Left, stop)),
            )
            .into_any_element()
    }

    /// The shown Team, read-only: its Leader, then the other Roles.
    fn render_team_detail(
        &self,
        connection: &ServerConnection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(team) = &self.experts.team else {
            return note(t!("experts.loading"), cx);
        };
        let kept = self.experts.shown != Some(Shown::Template);
        let unfit = kept.then(|| no_start(team, connection)).flatten();
        let muted = cx.theme().muted_foreground;
        let members: Vec<&Role> = team.roles.iter().filter(|role| !role.leader).collect();
        div()
            .id("team-detail-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(centered(
                PAGE_WIDTH,
                v_flex()
                    .debug_selector(|| "team-detail".into())
                    .w_full()
                    .py_6()
                    .gap_4()
                    .when(!team.description.is_empty(), |this| {
                        this.child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child(team.description.clone()),
                        )
                    })
                    .children(unfit.map(|why| unfit_line(why, cx)))
                    .children(team.leader().map(|role| self.render_role_card(role, cx)))
                    .when(!members.is_empty(), |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(t!("experts.members", count = team.max_members)),
                        )
                        .child(
                            div().grid().grid_cols(2).gap_3().children(
                                members
                                    .into_iter()
                                    .map(|role| self.render_role_card(role, cx)),
                            ),
                        )
                    }),
            ))
            .into_any_element()
    }

    /// A Role read-only: its Agent, its description, and its prompt folded when long.
    fn render_role_card(&self, role: &Role, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let unfolded = self.experts.unfolded.contains(&role.name);
        let lines: Vec<&str> = role.prompt.lines().collect();
        let long = lines.len() > 3 || role.prompt.len() > FOLDED_PROMPT_BYTES;
        // A clamp counts wrapped lines, not line breaks: folded, past the third is cut here.
        let prompt = if unfolded || lines.len() <= 3 {
            role.prompt.clone()
        } else {
            format!("{}…", lines[..3].join("\n"))
        };
        let name = role.name.clone();
        let owner = cx.weak_entity();
        let fold = long.then(|| {
            Button::new(SharedString::from(format!("team-role-fold-{name}")))
                .debug_selector({
                    let name = name.clone();
                    move || format!("team-role-fold-{name}")
                })
                .ghost()
                .xsmall()
                .label(if unfolded {
                    t!("experts.role.show_less")
                } else {
                    t!("experts.role.show_all")
                })
                .on_click(move |_, _, cx| {
                    let name = name.clone();
                    let _ = owner.update(cx, |this, cx| {
                        if !this.experts.unfolded.remove(&name) {
                            this.experts.unfolded.insert(name);
                        }
                        cx.notify();
                    });
                })
        });
        let debug = format!("team-role-{}", role.name);
        v_flex()
            .debug_selector(move || debug.clone())
            .gap_2()
            .p_4()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.group_box)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(crate::widgets::icons::agent_mark(role.agent, muted).size_4())
                    .child(div().text_sm().font_semibold().child(role.name.clone()))
                    .child(div().text_xs().text_color(muted).child(role.agent.label()))
                    .child(div().flex_1())
                    .when(role.leader, |this| this.child(leader_badge(cx))),
            )
            .when(!role.description.is_empty(), |this| {
                this.child(div().text_sm().child(role.description.clone()))
            })
            .when(!role.prompt.is_empty(), |this| {
                this.child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(t!("experts.role.prompt")),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .when(!unfolded, |this| this.line_clamp(3).text_ellipsis())
                                .child(prompt),
                        )
                        .children(fold.map(|fold| h_flex().child(fold))),
                )
            })
            .into_any_element()
    }
}
