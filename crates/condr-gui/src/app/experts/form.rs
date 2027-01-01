//! The Experts page's form (ADR 0082): a Team's name, description and Member limit, and its
//! Roles, the Leader first. Nothing is kept until Save; Cancel and leaving with changes ask.

use super::super::{Continuation, shared};
use super::*;
use crate::widgets::agent_menu::agent_menu;
use crate::widgets::choice::{Choice, ChoiceStyle, open_choice};
use condr_core::{
    DEFAULT_TEAM_MEMBERS, MAX_ROLE_PROMPT_BYTES, MAX_TEAM_DESCRIPTION_BYTES, MAX_TEAM_MEMBERS,
    MAX_TEAM_NAME_BYTES, MAX_TEAM_ROLES, Role, RoleSettings, Team, TeamId, valid_role_name,
};
use gpui_kit::component::input::{NumberInput, Textarea, TextareaState};
use gpui_kit::component::slider::SliderState;
use rust_i18n::t;
use std::borrow::Cow;

/// Which field a refusal sits under.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::app) enum TeamField {
    Name,
    MaxMembers,
    /// A Role's name, by its place.
    Role(usize),
    /// The whole form: what the Server said, or a failure to send.
    Form,
}

pub(in crate::app) struct RoleForm {
    pub(in crate::app) name: Entity<InputState>,
    pub(in crate::app) agent: AgentKind,
    pub(in crate::app) description: Entity<InputState>,
    pub(in crate::app) prompt: Entity<TextareaState>,
    pub(in crate::app) leader: bool,
    pub(in crate::app) settings: RoleSettings,
    /// The effort in the model's menu, while that is open.
    pub(super) effort: Option<WeakEntity<SliderState>>,
}

pub(in crate::app) struct TeamForm {
    pub(in crate::app) key: ConnectionKey,
    /// Its id once kept; `None` for a new Team.
    pub(in crate::app) id: Option<TeamId>,
    /// What it held when fetched, or what a new one started from; changes are told
    /// against it.
    pub(in crate::app) saved: Team,
    pub(in crate::app) name: Entity<InputState>,
    pub(in crate::app) description: Entity<InputState>,
    pub(in crate::app) max_members: Entity<InputState>,
    /// The Leader first.
    pub(in crate::app) roles: Vec<RoleForm>,
    pub(in crate::app) saving: bool,
    pub(in crate::app) error: Option<(TeamField, String)>,
}

/// The Agent a new Role starts with: the first the Agent menu offers that can be chosen, or
/// Claude Code where none can.
pub(in crate::app) fn first_agent(connection: Option<&ServerConnection>) -> AgentKind {
    let agents = connection.map(|connection| connection.agents.with_a_chat());
    let mut agents = agents.into_iter().flatten();
    let first = agents.find(|(_, installed)| *installed);
    first.map_or(AgentKind::Claude, |(agent, _)| agent)
}

/// The Team a blank form starts from: one Leader Role on `agent`.
pub(in crate::app) fn blank(agent: AgentKind) -> Team {
    Team {
        id: None,
        name: String::new(),
        description: String::new(),
        max_members: DEFAULT_TEAM_MEMBERS,
        roles: vec![Role {
            name: "lead".into(),
            agent,
            description: String::new(),
            prompt: String::new(),
            leader: true,
            settings: RoleSettings::default(),
        }],
    }
}

/// Why no Role can have `agent`.
fn no_chat(agent: AgentKind) -> String {
    t!("experts.role.no_chat", agent = agent.label()).into()
}

fn text(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().to_string()
}

impl RoleForm {
    fn new(role: &Role, window: &mut Window, cx: &mut Context<Condr>) -> Self {
        Self {
            name: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(role.name.clone())
                    .placeholder(t!("experts.role.name_placeholder"))
            }),
            agent: role.agent,
            description: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(role.description.clone())
                    .placeholder(t!("experts.role.description_placeholder"))
            }),
            prompt: cx.new(|cx| {
                let mut prompt = TextareaState::new(window, cx)
                    .default_value(role.prompt.clone())
                    .placeholder(t!("experts.role.prompt_placeholder"));
                // A fixed height: auto_grow measures after the first frame, so a
                // longer prompt opened short and then jumped.
                prompt.set_rows(5, cx);
                prompt
            }),
            leader: role.leader,
            settings: role.settings.clone(),
            effort: None,
        }
    }

    fn role(&self, cx: &App) -> Role {
        Role {
            name: text(&self.name, cx).trim().to_owned(),
            agent: self.agent,
            description: text(&self.description, cx).trim().to_owned(),
            prompt: self.prompt.read(cx).value().to_string(),
            leader: self.leader,
            settings: self.settings.clone(),
        }
    }
}

impl TeamForm {
    /// The form of `team`: a kept one, the template, or a blank one.
    pub(in crate::app) fn new(
        key: ConnectionKey,
        team: &Team,
        window: &mut Window,
        cx: &mut Context<Condr>,
    ) -> Self {
        let mut saved = team.clone();
        // The Leader shows first; a Team kept by the CLI may hold it anywhere.
        if let Some(at) = saved.roles.iter().position(|role| role.leader) {
            let leader = saved.roles.remove(at);
            saved.roles.insert(0, leader);
        }
        let mut input = |value: String, placeholder: Cow<'static, str>, cx: &mut Context<Condr>| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value(value)
                    .placeholder(placeholder)
            })
        };
        let name = input(saved.name.clone(), t!("experts.form.name_placeholder"), cx);
        let description = input(
            saved.description.clone(),
            t!("experts.form.description_placeholder"),
            cx,
        );
        let max_members = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(saved.max_members.to_string())
                .step(1.)
                .min(1.)
                .max(f64::from(MAX_TEAM_MEMBERS))
        });
        let roles = saved
            .roles
            .iter()
            .map(|role| RoleForm::new(role, window, cx))
            .collect();
        Self {
            key,
            id: saved.id,
            saved,
            name,
            description,
            max_members,
            roles,
            saving: false,
            error: None,
        }
    }

    /// The Team the form holds now, its Member limit 0 when it is not a number.
    pub(in crate::app) fn team(&self, cx: &App) -> Team {
        Team {
            id: self.id,
            name: text(&self.name, cx).trim().to_owned(),
            description: text(&self.description, cx).trim().to_owned(),
            max_members: text(&self.max_members, cx).trim().parse().unwrap_or(0),
            roles: self.roles.iter().map(|role| role.role(cx)).collect(),
        }
    }

    pub(in crate::app) fn changed(&self, cx: &App) -> bool {
        self.team(cx) != self.saved
    }

    pub(in crate::app) fn error_for(&self, field: TeamField) -> Option<String> {
        self.error
            .as_ref()
            .filter(|(at, _)| *at == field)
            .map(|(_, message)| message.clone())
    }

    /// The first rule the form breaks, under its field; the Server checks them again.
    fn refusal(&self, cx: &App) -> Option<(TeamField, String)> {
        let team = self.team(cx);
        if team.name.is_empty() || team.name.len() > MAX_TEAM_NAME_BYTES {
            return Some((TeamField::Name, t!("experts.form.name_required").into()));
        }
        let least = team.roles.len() as u32;
        if !(least..=MAX_TEAM_MEMBERS).contains(&team.max_members) {
            let range = t!(
                "experts.form.max_members_range",
                min = least,
                max = MAX_TEAM_MEMBERS
            );
            return Some((TeamField::MaxMembers, range.into()));
        }
        if team.description.len() > MAX_TEAM_DESCRIPTION_BYTES {
            return Some((TeamField::Form, t!("experts.form.too_long").into()));
        }
        if team.roles.iter().filter(|role| role.leader).count() != 1 {
            return Some((TeamField::Form, t!("experts.form.one_leader").into()));
        }
        for (index, role) in team.roles.iter().enumerate() {
            if !valid_role_name(&role.name) {
                return Some((TeamField::Role(index), t!("experts.role.name_rule").into()));
            }
            if team.roles[..index]
                .iter()
                .any(|other| other.name == role.name)
            {
                return Some((
                    TeamField::Role(index),
                    t!("experts.role.name_taken", name = role.name).into(),
                ));
            }
            if !can_join_team(role.agent) {
                return Some((TeamField::Role(index), no_chat(role.agent)));
            }
            if role.description.len() > MAX_TEAM_DESCRIPTION_BYTES
                || role.prompt.len() > MAX_ROLE_PROMPT_BYTES
            {
                return Some((TeamField::Role(index), t!("experts.form.too_long").into()));
            }
        }
        None
    }

    /// The name the form's dialogs call it by.
    fn display_name(&self, cx: &App) -> String {
        match text(&self.name, cx).trim() {
            "" => t!("experts.form.new_team").into_owned(),
            name => name.to_owned(),
        }
    }
}

impl Condr {
    pub(in crate::app) fn save_team_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.experts.form else {
            return;
        };
        if let Some(refusal) = form.refusal(cx) {
            form.error = Some(refusal);
            cx.notify();
            return;
        }
        let team = form.team(cx);
        let key = form.key;
        let sent = self.connection_mut(key).and_then(|connection| {
            connection.device_teams.send(
                &mut connection.outbox,
                TeamRequest::SetTeam(team),
                TeamPurpose::Save,
            )
        });
        let device = self
            .connection(key)
            .map(|connection| connection.label.clone())
            .unwrap_or_default();
        let form = self.experts.form.as_mut().expect("checked");
        match sent {
            Some(_) => {
                form.saving = true;
                form.error = None;
            }
            None => {
                form.error = Some((
                    TeamField::Form,
                    t!("experts.not_connected", device = device).into(),
                ));
            }
        }
        cx.notify();
    }

    /// Saved: the form gives way to the Team as kept.
    pub(in crate::app) fn team_saved(
        &mut self,
        key: ConnectionKey,
        team: Team,
        cx: &mut Context<Self>,
    ) {
        if self
            .experts
            .form
            .as_ref()
            .is_some_and(|form| form.key == key && form.saving)
        {
            self.experts.form = None;
            self.experts.unfolded.clear();
            self.experts.shown = Some(Shown::Team(team.name.clone()));
            self.experts.team = Some(team);
        }
        self.list_teams(key);
        cx.notify();
    }

    pub(in crate::app) fn team_form_refused(
        &mut self,
        key: ConnectionKey,
        error: condr_core::protocol::Failure,
        cx: &mut Context<Self>,
    ) {
        if let Some(form) = self.experts.form.as_mut().filter(|form| form.key == key) {
            form.saving = false;
            form.error = Some((TeamField::Form, error.message));
        } else {
            self.report_error(t!("experts.request_failed", error = error.message), cx);
        }
        cx.notify();
    }

    /// `name` is gone: when the page showed it, it shows the cards.
    pub(in crate::app) fn team_deleted(
        &mut self,
        key: ConnectionKey,
        name: &str,
        cx: &mut Context<Self>,
    ) {
        if self.experts.device == Some(key)
            && self.experts.shown == Some(Shown::Team(name.to_owned()))
        {
            self.experts.shown = None;
            self.experts.team = None;
            self.experts.form = None;
        }
        self.list_teams(key);
        cx.notify();
    }

    /// Delete on a Team: asks, then deletes it from the page's Device.
    pub(in crate::app) fn delete_team(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.experts.device else {
            return;
        };
        crate::widgets::dialogs::confirm_danger(
            cx.weak_entity(),
            crate::widgets::dialogs::DangerConfirm::new(
                t!("experts.delete.title", name = name),
                t!("experts.delete.description"),
                t!("experts.delete.ok"),
            ),
            move |this, _, cx| {
                let name = name.clone();
                if let Some(connection) = this.connection_mut(key) {
                    connection.device_teams.send(
                        &mut connection.outbox,
                        TeamRequest::DeleteTeam(name.clone()),
                        TeamPurpose::Delete(name),
                    );
                }
                cx.notify();
            },
            window,
            cx,
        );
    }

    /// Cancel: the form goes, after asking when it was changed; a new Team's form goes back
    /// to the cards, a kept one's to the Team.
    pub(in crate::app) fn cancel_team_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.experts.form else {
            return;
        };
        let close = |this: &mut Condr, cx: &mut Context<Condr>| {
            this.experts.form = None;
            if this.experts.shown == Some(Shown::New) {
                this.experts.shown = None;
            }
            cx.notify();
        };
        if !form.changed(cx) {
            return close(self, cx);
        }
        crate::widgets::dialogs::confirm_danger(
            cx.weak_entity(),
            crate::widgets::dialogs::DangerConfirm::new(
                t!("experts.discard.title", name = form.display_name(cx)),
                t!("experts.discard.description"),
                t!("experts.discard.ok"),
            ),
            move |this, _, cx| close(this, cx),
            window,
            cx,
        );
    }

    /// Runs `then` once the open form may go: at once when nothing would be lost, else
    /// after asking Save, Discard or Cancel.
    pub(in crate::app) fn leave_team_form(
        &mut self,
        then: Continuation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &self.experts.form else {
            return then(self, window, cx);
        };
        if !form.changed(cx) {
            return then(self, window, cx);
        }
        let name = form.display_name(cx);
        let discard = shared(then);
        open_choice(
            cx.weak_entity(),
            t!("experts.unsaved.title", name = name).into_owned(),
            t!("experts.unsaved.description").into_owned(),
            vec![
                Choice::<Self>::new(
                    "discard",
                    t!("experts.unsaved.discard"),
                    ChoiceStyle::Plain,
                    true,
                    move |this, window, cx| {
                        this.experts.form = None;
                        if let Some(then) = discard.borrow_mut().take() {
                            then(this, window, cx);
                        }
                        cx.notify();
                    },
                ),
                Choice::<Self>::new(
                    "cancel",
                    t!("experts.unsaved.cancel"),
                    ChoiceStyle::Plain,
                    true,
                    |_, _, _| {},
                ),
                Choice::<Self>::new(
                    "save",
                    t!("experts.unsaved.save"),
                    ChoiceStyle::Primary,
                    true,
                    |this, _, cx| this.save_team_form(cx),
                ),
            ],
            window,
            cx,
        );
    }

    pub(in crate::app) fn add_team_role(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.experts.form else {
            return;
        };
        if form.roles.len() >= MAX_TEAM_ROLES {
            return;
        }
        let agent = first_agent(self.connection(form.key));
        let role = Role {
            name: String::new(),
            agent,
            description: String::new(),
            prompt: String::new(),
            leader: false,
            settings: RoleSettings::default(),
        };
        let role = RoleForm::new(&role, window, cx);
        if let Some(form) = &mut self.experts.form {
            form.roles.push(role);
        }
        self.ask_role_offers();
        cx.notify();
    }

    pub(in crate::app) fn edit_team_role(
        &mut self,
        index: usize,
        edit: impl FnOnce(&mut Vec<RoleForm>),
        cx: &mut Context<Self>,
    ) {
        if let Some(form) = &mut self.experts.form
            && index < form.roles.len()
        {
            edit(&mut form.roles);
            form.error = None;
            cx.notify();
        }
    }

    /// The form in place of the Team: its fields, its Roles, and Cancel and Save under them.
    pub(in crate::app) fn render_team_form(
        &self,
        form: &TeamForm,
        connection: &ServerConnection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label =
            |text: Cow<'static, str>| div().text_sm().font_semibold().child(text.into_owned());
        let agents = connection.agents.with_a_chat();
        let roles = (0..form.roles.len())
            .map(|index| self.render_role_form(form, index, &agents, cx))
            .collect::<Vec<_>>();
        let field_error = |field| crate::widgets::dialogs::field_error(form.error_for(field), cx);
        let (add_owner, cancel_owner, save_owner) =
            (cx.weak_entity(), cx.weak_entity(), cx.weak_entity());
        let fit = form.roles.iter().all(|role| can_join_team(role.agent));
        let can_save = fit && !form.saving && (form.id.is_none() || form.changed(cx));
        let fields = v_flex()
            .debug_selector(|| "team-form".into())
            .w_full()
            .py_6()
            .gap_5()
            .child(
                v_flex()
                    .gap_1()
                    .child(label(t!("experts.form.name")))
                    .child(
                        div()
                            .debug_selector(|| "team-form-name".into())
                            .child(Input::new(&form.name)),
                    )
                    .children(field_error(TeamField::Name)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(label(t!("experts.form.description")))
                    .child(Input::new(&form.description)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(label(t!("experts.form.max_members")))
                    .child(
                        div()
                            .debug_selector(|| "team-form-max-members".into())
                            .w(rems(9.))
                            .child(NumberInput::new(&form.max_members)),
                    )
                    .children(field_error(TeamField::MaxMembers)),
            )
            .child(
                v_flex()
                    .gap_3()
                    .child(label(t!("experts.form.roles")))
                    .children(roles)
                    .child(
                        Button::new("team-role-add")
                            .debug_selector(|| "team-role-add".into())
                            .outline()
                            .w_full()
                            .icon(IconName::Plus)
                            .label(t!("experts.role.add"))
                            .disabled(form.roles.len() >= MAX_TEAM_ROLES)
                            .on_click(move |_, window, cx| {
                                let _ =
                                    add_owner.update(cx, |this, cx| this.add_team_role(window, cx));
                            }),
                    )
                    .children(field_error(TeamField::Form)),
            );
        let buttons = h_flex()
            .debug_selector(|| "team-form-buttons".into())
            .w_full()
            .gap_2()
            .child(div().flex_1())
            .child(
                Button::new("team-form-cancel")
                    .debug_selector(|| "team-form-cancel".into())
                    .outline()
                    .label(t!("dialogs.cancel"))
                    .on_click(move |_, window, cx| {
                        let _ =
                            cancel_owner.update(cx, |this, cx| this.cancel_team_form(window, cx));
                    }),
            )
            .child(
                Button::new("team-form-save")
                    .debug_selector(|| "team-form-save".into())
                    .primary()
                    .label(t!("experts.form.save"))
                    .loading(form.saving)
                    .disabled(!can_save)
                    .on_click(move |_, _, cx| {
                        let _ = save_owner.update(cx, |this, cx| this.save_team_form(cx));
                    }),
            );
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("team-form-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(centered(PAGE_WIDTH, fields)),
            )
            .child(
                div()
                    .flex_none()
                    .py_3()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(centered(PAGE_WIDTH, buttons)),
            )
            .into_any_element()
    }

    /// A Role's fields: its name, Agent and ⋯ on one line, then its description and prompt.
    fn render_role_form(
        &self,
        form: &TeamForm,
        index: usize,
        agents: &[(AgentKind, bool)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let role = &form.roles[index];
        let owner = cx.weak_entity();
        let count = form.roles.len();
        let muted = cx.theme().muted_foreground;
        let chosen = role.agent;
        let agents = agents.to_vec();
        let (key, agent_owner, asking) = (form.key, owner.clone(), owner.clone());
        let agent = Button::new(("team-role-agent", index))
            .debug_selector(move || format!("team-role-agent-{index}"))
            .outline()
            .icon(crate::widgets::icons::agent_mark(chosen, muted))
            .label(chosen.label())
            .dropdown_caret(true)
            .dropdown_menu(move |menu, window, cx| {
                let owner = agent_owner.clone();
                let choose = move |agent: AgentKind, cx: &mut App| {
                    let _ = owner.update(cx, |this, cx| this.set_role_agent(index, agent, cx));
                };
                agent_menu(menu, &agents, chosen, choose, window, cx)
            })
            // One installed meanwhile is there to choose.
            .on_open_change(move |open, _, cx| {
                if *open {
                    let _ = asking.update(cx, |this, _| this.ask_chat_agents(key));
                }
            });
        let leader = role.leader;
        let more = Button::new(("team-role-more", index))
            .debug_selector(move || format!("team-role-more-{index}"))
            .ghost()
            .icon(Icon::new(Glyph::Ellipsis))
            .tooltip(t!("experts.more"))
            .dropdown_menu(move |menu, _, _| {
                let (make_leader, remove) = (owner.clone(), owner.clone());
                menu.item(
                    PopupMenuItem::new(t!("experts.role.make_leader"))
                        .disabled(leader)
                        .on_click(move |_, _, cx| {
                            let _ = make_leader.update(cx, |this, cx| {
                                this.edit_team_role(
                                    index,
                                    |roles| {
                                        // The Leader shows first.
                                        let mut role = roles.remove(index);
                                        for other in roles.iter_mut() {
                                            other.leader = false;
                                        }
                                        role.leader = true;
                                        roles.insert(0, role);
                                    },
                                    cx,
                                )
                            });
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(t!("experts.role.remove"))
                        .disabled(count < 2)
                        .on_click(move |_, _, cx| {
                            let _ = remove.update(cx, |this, cx| {
                                this.edit_team_role(
                                    index,
                                    |roles| {
                                        let leader = roles.remove(index).leader;
                                        // The Team keeps a Leader: the first Role takes over.
                                        if leader && let Some(first) = roles.first_mut() {
                                            first.leader = true;
                                        }
                                    },
                                    cx,
                                )
                            });
                        }),
                )
            });
        let settings = self.render_role_settings(form, index, cx);
        let sublabel =
            |text: Cow<'static, str>| div().text_xs().text_color(muted).child(text.into_owned());
        v_flex()
            .debug_selector(move || format!("team-role-{index}"))
            .gap_3()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    // Marks where each Role starts.
                    .child(Icon::new(Glyph::UserRound).size_5().text_color(muted))
                    .child(
                        div()
                            .debug_selector(move || format!("team-role-name-{index}"))
                            .w(rems(10.))
                            .child(Input::new(&role.name)),
                    )
                    .child(agent)
                    .child(div().flex_1())
                    .when(role.leader, |this| this.child(leader_badge(cx)))
                    .child(more),
            )
            .children(crate::widgets::dialogs::field_error(
                form.error_for(TeamField::Role(index))
                    .or_else(|| (!can_join_team(chosen)).then(|| no_chat(chosen))),
                cx,
            ))
            .children(settings)
            .child(
                v_flex()
                    .gap_1()
                    .child(sublabel(t!("experts.role.description")))
                    .child(Input::new(&role.description)),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(sublabel(t!("experts.role.prompt")))
                    .child(Textarea::new(&role.prompt)),
            )
            .into_any_element()
    }
}
