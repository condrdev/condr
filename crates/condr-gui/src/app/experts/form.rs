//! The Experts page's form (ADR 0082): a Team's name, description and Member limit, and its
//! Roles, one of them the Leader. Nothing is kept until Save; leaving with changes asks.

use super::super::{Choice, ChoiceStyle, Continuation, shared};
use super::*;
use condr_core::{
    DEFAULT_TEAM_MEMBERS, MAX_ROLE_PROMPT_BYTES, MAX_TEAM_DESCRIPTION_BYTES, MAX_TEAM_MEMBERS,
    MAX_TEAM_NAME_BYTES, MAX_TEAM_ROLES, Role, Team, TeamCommand, TeamId, can_join_team,
    valid_role_name,
};
use gpui_kit::component::input::{Textarea, TextareaState};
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
}

pub(in crate::app) struct TeamForm {
    pub(in crate::app) key: ConnectionKey,
    /// Its id once kept; `None` for a new Team.
    pub(in crate::app) id: Option<TeamId>,
    /// What it held when fetched or last saved; changes are told against it.
    pub(in crate::app) saved: Team,
    pub(in crate::app) name: Entity<InputState>,
    pub(in crate::app) description: Entity<InputState>,
    pub(in crate::app) max_members: Entity<InputState>,
    pub(in crate::app) roles: Vec<RoleForm>,
    pub(in crate::app) saving: bool,
    pub(in crate::app) error: Option<(TeamField, String)>,
}

/// The Team a new form starts from: one Leader Role.
fn template() -> Team {
    Team {
        id: None,
        name: String::new(),
        description: String::new(),
        max_members: DEFAULT_TEAM_MEMBERS,
        roles: vec![Role {
            name: "lead".into(),
            agent: AgentKind::Claude,
            description: String::new(),
            prompt: String::new(),
            leader: true,
        }],
    }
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
                TextareaState::new(window, cx)
                    .auto_grow(3, 10)
                    .default_value(role.prompt.clone())
                    .placeholder(t!("experts.role.prompt_placeholder"))
            }),
            leader: role.leader,
        }
    }

    fn role(&self, cx: &App) -> Role {
        Role {
            name: text(&self.name, cx).trim().to_owned(),
            agent: self.agent,
            description: text(&self.description, cx).trim().to_owned(),
            prompt: self.prompt.read(cx).value().to_string(),
            leader: self.leader,
        }
    }
}

impl TeamForm {
    /// The form of `team`, or of a new Team.
    pub(in crate::app) fn new(
        key: ConnectionKey,
        team: Option<&Team>,
        window: &mut Window,
        cx: &mut Context<Condr>,
    ) -> Self {
        let saved = team.cloned().unwrap_or_else(template);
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
        let max_members = input(saved.max_members.to_string(), Cow::Borrowed(""), cx);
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
        if !(1..=MAX_TEAM_MEMBERS).contains(&team.max_members) {
            return Some((
                TeamField::MaxMembers,
                t!("experts.form.max_members_range", max = MAX_TEAM_MEMBERS).into(),
            ));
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
            if role.description.len() > MAX_TEAM_DESCRIPTION_BYTES
                || role.prompt.len() > MAX_ROLE_PROMPT_BYTES
            {
                return Some((TeamField::Role(index), t!("experts.form.too_long").into()));
            }
        }
        None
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
            connection.send_team(TeamCommand::Set { team }, TeamRequest::Save)
        });
        let form = self.experts.form.as_mut().expect("checked");
        match sent {
            Some(_) => {
                form.saving = true;
                form.error = None;
            }
            None => {
                let device = self
                    .connection(key)
                    .map(|c| c.label.clone())
                    .unwrap_or_default();
                let form = self.experts.form.as_mut().expect("checked");
                form.error = Some((
                    TeamField::Form,
                    t!("experts.not_connected", device = device).into(),
                ));
            }
        }
        cx.notify();
    }

    pub(in crate::app) fn team_saved(
        &mut self,
        key: ConnectionKey,
        team: Team,
        cx: &mut Context<Self>,
    ) {
        if let Some(form) = self.experts.form.as_mut().filter(|form| form.key == key) {
            form.saving = false;
            form.error = None;
            form.id = team.id;
            form.saved = team.clone();
            self.experts.selected = Some(Selected::Team(team.name));
        }
        self.list_teams(key);
        cx.notify();
    }

    pub(in crate::app) fn team_form_refused(
        &mut self,
        key: ConnectionKey,
        error: condr_core::TeamError,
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

    pub(in crate::app) fn team_deleted(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        if self
            .experts
            .form
            .as_ref()
            .is_some_and(|form| form.key == key)
        {
            self.experts.form = None;
            self.experts.selected = None;
        }
        self.list_teams(key);
        cx.notify();
    }

    pub(in crate::app) fn delete_team_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &self.experts.form else {
            return;
        };
        let (key, name) = (form.key, form.saved.name.clone());
        super::super::dialogs::confirm_danger(
            cx.weak_entity(),
            super::super::dialogs::DangerConfirm::new(
                t!("experts.delete.title", name = name),
                t!("experts.delete.description"),
                t!("experts.delete.ok"),
            ),
            move |this, _, cx| {
                let name = name.clone();
                if let Some(connection) = this.connection_mut(key) {
                    connection.send_team(TeamCommand::Delete { team: name }, TeamRequest::Delete);
                }
                cx.notify();
            },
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
        let name = match text(&form.name, cx).trim() {
            "" => t!("experts.form.new_team").into_owned(),
            name => name.to_owned(),
        };
        let discard = shared(then);
        self.open_choice(
            t!("experts.unsaved.title", name = name).into_owned(),
            t!("experts.unsaved.description").into_owned(),
            vec![
                Choice::new(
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
                Choice::new(
                    "cancel",
                    t!("experts.unsaved.cancel"),
                    ChoiceStyle::Plain,
                    true,
                    |_, _, _| {},
                ),
                Choice::new(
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
        let Some(form) = &mut self.experts.form else {
            return;
        };
        if form.roles.len() >= MAX_TEAM_ROLES {
            return;
        }
        let role = Role {
            name: String::new(),
            agent: AgentKind::Codex,
            description: String::new(),
            prompt: String::new(),
            leader: false,
        };
        let role = RoleForm::new(&role, window, cx);
        if let Some(form) = &mut self.experts.form {
            form.roles.push(role);
        }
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

    /// The Role form's fields, in its place in the list.
    pub(in crate::app) fn render_role_form(
        &self,
        form: &TeamForm,
        index: usize,
        available: Option<&[AgentKind]>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let role = &form.roles[index];
        let owner = cx.weak_entity();
        let count = form.roles.len();
        let muted = cx.theme().muted_foreground;
        let agent_owner = owner.clone();
        let chosen = role.agent;
        let agents: Vec<(AgentKind, bool)> = AgentKind::ALL
            .into_iter()
            .filter(|agent| can_join_team(*agent))
            .map(|agent| (agent, available.is_none_or(|kinds| kinds.contains(&agent))))
            .collect();
        let agent = Button::new(("team-role-agent", index))
            .debug_selector(move || format!("team-role-agent-{index}"))
            .outline()
            .small()
            .label(chosen.label())
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                agents.iter().fold(menu, |menu, (agent, installed)| {
                    let (owner, agent) = (agent_owner.clone(), *agent);
                    let label = if *installed {
                        agent.label().to_owned()
                    } else {
                        t!("experts.role.not_installed", agent = agent.label()).into_owned()
                    };
                    menu.item(PopupMenuItem::new(label).checked(agent == chosen).on_click(
                        move |_, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.edit_team_role(index, |roles| roles[index].agent = agent, cx)
                            });
                        },
                    ))
                })
            });
        let leader_owner = owner.clone();
        let leader = div()
            .debug_selector(move || format!("team-role-leader-{index}"))
            .child(
                Radio::new(("team-role-leader", index))
                    .small()
                    .label(t!("experts.role.leader").into_owned())
                    .checked(role.leader)
                    .on_click(move |_, _, cx| {
                        let _ = leader_owner.update(cx, |this, cx| {
                            this.edit_team_role(
                                index,
                                |roles| {
                                    for (at, role) in roles.iter_mut().enumerate() {
                                        role.leader = at == index;
                                    }
                                },
                                cx,
                            )
                        });
                    }),
            );
        let button =
            |id: &'static str, icon: IconName, tooltip: Cow<'static, str>, enabled: bool| {
                Button::new((id, index))
                    .debug_selector(move || format!("{id}-{index}"))
                    .ghost()
                    .xsmall()
                    .icon(icon)
                    .tooltip(tooltip)
                    .disabled(!enabled)
            };
        let (up, down, remove) = (owner.clone(), owner.clone(), owner);
        let controls = h_flex()
            .gap_1()
            .child(
                button(
                    "team-role-up",
                    IconName::ArrowUp,
                    t!("experts.role.move_up"),
                    index > 0,
                )
                .on_click(move |_, _, cx| {
                    let _ = up.update(cx, |this, cx| {
                        this.edit_team_role(index, |roles| roles.swap(index, index - 1), cx)
                    });
                }),
            )
            .child(
                button(
                    "team-role-down",
                    IconName::ArrowDown,
                    t!("experts.role.move_down"),
                    index + 1 < count,
                )
                .on_click(move |_, _, cx| {
                    let _ = down.update(cx, |this, cx| {
                        this.edit_team_role(index, |roles| roles.swap(index, index + 1), cx)
                    });
                }),
            )
            .child(
                button(
                    "team-role-remove",
                    IconName::Close,
                    t!("experts.role.remove"),
                    count > 1,
                )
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
            );
        v_flex()
            .debug_selector(move || format!("team-role-{index}"))
            .gap_2()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .debug_selector(move || format!("team-role-name-{index}"))
                            .w(rems(10.))
                            .child(Input::new(&role.name).small()),
                    )
                    .child(agent)
                    .child(leader)
                    .child(div().flex_1())
                    .child(controls),
            )
            .children(super::super::dialogs::field_error(
                form.error_for(TeamField::Role(index)),
                cx,
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t!("experts.role.description")),
            )
            .child(Input::new(&role.description).small())
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t!("experts.role.prompt")),
            )
            .child(Textarea::new(&role.prompt))
            .into_any_element()
    }
}
