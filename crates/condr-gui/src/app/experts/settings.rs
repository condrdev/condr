//! What a Role's Members start with (ADR 0120): the model with its effort and switches, and the
//! permission mode, each the CLI's own until one is chosen. The menus show what the Agent's CLI
//! offers on the Team's Device, as a Chat's composer does.

use super::super::chat::pickers::{
    Switched, choices, effort_ends, effort_name, effort_slider, switch_row, switches,
};
use super::*;
use crate::widgets::dropdown::capped_dropdown;
use condr_core::RoleSettings;
use condr_core::chat::{ChatChoice, ChatModel, ChatOffer, FAST_SPEED};
use gpui_kit::base::actions::{SelectLeft, SelectRight};
use gpui_kit::component::slider::{SliderEvent, SliderState};
use std::cell::Cell;

/// What the Agents of a Device's Roles offer, as last answered.
#[derive(Default)]
pub(in crate::app) struct AgentOffers {
    answered: HashMap<AgentKind, Result<ChatOffer, String>>,
    asked: HashMap<u64, AgentKind>,
}

impl AgentOffers {
    /// The stream is gone, and every answer it held with it.
    pub(in crate::app) fn connection_closed(&mut self) {
        self.asked.clear();
    }

    /// What the CLI of `agent` offers, as if it had answered.
    #[cfg(feature = "test-support")]
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(in crate::app) fn put(&mut self, agent: AgentKind, offer: ChatOffer) {
        self.answered.insert(agent, Ok(offer));
    }

    fn is_asked(&self, agent: AgentKind) -> bool {
        self.asked.values().any(|asked| *asked == agent)
    }

    fn offer(&self, agent: AgentKind) -> Option<&ChatOffer> {
        self.answered.get(&agent)?.as_ref().ok()
    }
}

/// The model `settings` name, as `offer` describes it.
fn model<'a>(settings: &RoleSettings, offer: Option<&'a ChatOffer>) -> Option<&'a ChatModel> {
    let id = settings.model.as_ref()?;
    offer?.models.iter().find(|model| model.id == *id)
}

/// `settings` with the model `id`, less what it does not have.
fn with_model(settings: &RoleSettings, id: String, offer: &ChatOffer) -> RoleSettings {
    let mut settings = RoleSettings {
        model: Some(id),
        ..settings.clone()
    };
    let model = model(&settings, Some(offer));
    let has = |effort: &String| {
        model.is_some_and(|model| model.efforts.iter().any(|choice| choice.id == *effort))
    };
    settings.effort = settings.effort.filter(has);
    if model.and_then(ChatModel::fast).is_none() {
        settings.speed = None;
    }
    settings
}

/// The choice `id` by its name, or by what it is called where the CLI does not say.
fn named(choices: &[ChatChoice], id: &str) -> String {
    let choice = choices.iter().find(|choice| choice.id == id);
    choice.map_or_else(|| id.to_owned(), |choice| choice.label.clone())
}

/// `Opus 5.6 · High`.
fn model_text(settings: &RoleSettings, offer: Option<&ChatOffer>) -> Option<String> {
    let id = settings.model.as_ref()?;
    let model = model(settings, offer);
    let name = model.map_or_else(|| id.clone(), |model| model.label.clone());
    let efforts = model.map_or(&[][..], |model| &model.efforts);
    let effort = settings.effort.as_ref().map(|id| named(efforts, id));
    Some(match effort {
        Some(effort) => format!("{name} · {effort}"),
        None => name,
    })
}

impl Condr {
    /// Asks what the Agents of the open form's Roles offer, which changes with their CLIs.
    pub(in crate::app) fn ask_role_offers(&mut self) {
        let Some(form) = &self.experts.form else {
            return;
        };
        let agents: HashSet<AgentKind> = form.roles.iter().map(|role| role.agent).collect();
        let Some(connection) = self.connection_mut(form.key) else {
            return;
        };
        if !connection.groups.supported {
            return;
        }
        let offers = &mut connection.device_teams.offers;
        for agent in agents {
            if can_join_team(agent)
                && !offers.is_asked(agent)
                && let Some(id) = connection
                    .outbox
                    .call(ChatRequest::GetChatOffer(ChatOfferQuery { agent }))
            {
                offers.asked.insert(id, agent);
            }
        }
    }

    pub(in crate::app) fn offer_answered(
        &mut self,
        key: ConnectionKey,
        id: u64,
        outcome: Result<ChatOffer, Failure>,
    ) {
        if let Some(connection) = self.connection_mut(key)
            && let Some(agent) = connection.device_teams.offers.asked.remove(&id)
        {
            let outcome = outcome.map_err(|failure| failure.message);
            let answered = &mut connection.device_teams.offers.answered;
            answered.insert(agent, outcome);
        }
    }

    /// A Role's Agent, and nothing of what the one before it was set to.
    pub(in crate::app) fn set_role_agent(
        &mut self,
        index: usize,
        agent: AgentKind,
        cx: &mut Context<Self>,
    ) {
        self.edit_team_role(
            index,
            |roles| {
                if roles[index].agent != agent {
                    roles[index].agent = agent;
                    roles[index].settings = RoleSettings::default();
                }
            },
            cx,
        );
        self.ask_role_offers();
    }

    /// Moves the effort in a Role's open menu by one, for the keys a menu has no use for.
    fn step_role_effort(
        &mut self,
        index: usize,
        by: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = self.experts.form.as_ref();
        let role = form.and_then(|form| form.roles.get(index));
        let Some(slider) = role.and_then(|role| role.effort.as_ref()?.upgrade()) else {
            return;
        };
        slider.update(cx, |slider, cx| {
            let to = slider.value().end() + by;
            let to = to.clamp(slider.min_value(), slider.max_value());
            slider.set_value(to, window, cx);
            cx.emit(SliderEvent::Release(to.into()));
        });
    }

    /// A Role's model and mode, side by side.
    pub(super) fn render_role_settings(
        &self,
        form: &TeamForm,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let role = &form.roles[index];
        let connection = self.connection(form.key)?;
        if !connection.groups.supported || !can_join_team(role.agent) {
            return None;
        }
        let offers = &connection.device_teams.offers;
        let offer = offers.offer(role.agent);
        let reading = offer.is_none() && offers.is_asked(role.agent);
        let muted = cx.theme().muted_foreground;
        let label = |text: Cow<'static, str>| {
            div()
                .flex_none()
                .text_xs()
                .text_color(muted)
                .child(text.into_owned())
        };
        let follows = || t!("experts.role.follows_cli").into_owned();
        let button = |id: &'static str, text: String| {
            Button::new((id, index))
                .debug_selector(move || format!("{id}-{index}"))
                .outline()
                .label(text)
                .dropdown_caret(true)
                .loading(reading)
                .disabled(reading)
        };
        let menu = RoleMenu {
            owner: cx.weak_entity(),
            index,
            settings: role.settings.clone(),
            offer: offer.cloned().unwrap_or_default(),
            failed: match offers.answered.get(&role.agent) {
                Some(Err(why)) => Some(why.clone().into()),
                _ => None,
            },
        };
        let on = |switched| match switched {
            Switched::Fast => role.settings.speed.is_some(),
            Switched::Ultracode => role.settings.ultracode == Some(true),
        };
        let marks = [Switched::Fast, Switched::Ultracode].into_iter();
        let marks = marks
            .filter(|switched| on(*switched))
            .map(|switched| Icon::new(switched.glyph()).size_3p5());
        let mode = role.settings.mode.as_ref().map(|id| {
            let modes = offer.map_or(&[][..], |offer| &offer.modes);
            named(modes, id)
        });
        let (models, modes) = (menu.clone(), menu);
        let model = button(
            "team-role-model",
            model_text(&role.settings, offer).unwrap_or_else(follows),
        )
        .children(marks)
        .dropdown_menu(move |menu, window, cx| models.models(menu, window, cx));
        let mode = button("team-role-mode", mode.unwrap_or_else(follows))
            .dropdown_menu(move |menu, _, _| modes.modes(menu));
        let field = |name, button: AnyElement| {
            h_flex()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(label(name))
                .child(button)
        };
        Some(
            h_flex()
                .flex_wrap()
                .gap_x_6()
                .gap_y_2()
                .child(field(
                    t!("experts.role.model"),
                    capped_dropdown(model)
                        .on_action(cx.listener(move |this, _: &SelectLeft, window, cx| {
                            this.step_role_effort(index, -1., window, cx)
                        }))
                        .on_action(cx.listener(move |this, _: &SelectRight, window, cx| {
                            this.step_role_effort(index, 1., window, cx)
                        }))
                        .into_any_element(),
                ))
                .child(field(
                    t!("experts.role.mode"),
                    capped_dropdown(mode).into_any_element(),
                ))
                .into_any_element(),
        )
    }
}

/// What a Role's two menus are made of.
#[derive(Clone)]
struct RoleMenu {
    owner: WeakEntity<Condr>,
    index: usize,
    settings: RoleSettings,
    offer: ChatOffer,
    /// Why there is nothing to choose.
    failed: Option<SharedString>,
}

impl RoleMenu {
    fn change(
        &self,
        change: impl Fn(&mut RoleSettings, String) + Clone + 'static,
    ) -> impl Fn(String, &mut App) + Clone + 'static {
        let (owner, index) = (self.owner.clone(), self.index);
        move |chosen, cx| {
            let _ = owner.update(cx, |this, cx| {
                this.edit_team_role(
                    index,
                    |roles| change(&mut roles[index].settings, chosen),
                    cx,
                );
            });
        }
    }

    /// The CLI's own first, and why there is no other.
    fn top(
        &self,
        menu: PopupMenu,
        chosen: bool,
        clear: impl Fn(&mut RoleSettings) + Clone + 'static,
    ) -> PopupMenu {
        let clear = self.change(move |settings, _| clear(settings));
        let menu = menu.item(
            PopupMenuItem::new(t!("experts.role.follows_cli"))
                .checked(!chosen)
                .on_click(move |_, _, cx| clear(String::new(), cx)),
        );
        match &self.failed {
            Some(why) => menu.separator().label(why.clone()),
            None => menu,
        }
    }

    fn modes(&self, menu: PopupMenu) -> PopupMenu {
        let current = self.settings.mode.as_deref();
        let menu = self.top(menu, current.is_some(), |settings| settings.mode = None);
        let menu = menu.when(!self.offer.modes.is_empty(), PopupMenu::separator);
        let choose = self.change(|settings, id| settings.mode = Some(id));
        choices(menu, &self.offer.modes, current, choose)
    }

    fn models(
        &self,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let current = self.settings.model.as_deref();
        let menu = self.top(menu, current.is_some(), |settings| {
            *settings = RoleSettings {
                mode: settings.mode.take(),
                ..RoleSettings::default()
            };
        });
        let models: Vec<ChatChoice> = self
            .offer
            .models
            .iter()
            .map(|model| ChatChoice {
                id: model.id.clone(),
                label: model.label.clone(),
                description: model.description.clone(),
            })
            .collect();
        let offer = self.offer.clone();
        let choose = self.change(move |settings, id| {
            *settings = with_model(settings, id, &offer);
        });
        let menu = menu
            .min_w(rems(16.).to_pixels(window.rem_size()))
            .when(!models.is_empty(), PopupMenu::separator);
        let menu = choices(menu, &models, current, choose);
        let Some(model) = model(&self.settings, Some(&self.offer)) else {
            return menu;
        };
        let menu = if model.efforts.len() > 1 {
            self.effort(menu, model.efforts.clone(), cx)
        } else {
            menu
        };
        let switches = switches(Some(model), self.offer.abilities);
        let menu = menu.when(!switches.is_empty(), PopupMenu::separator);
        switches.into_iter().fold(menu, |menu, (switched, hint)| {
            let on = match switched {
                Switched::Fast => self.settings.speed.is_some(),
                Switched::Ultracode => self.settings.ultracode == Some(true),
            };
            let press = self.change(move |settings, _| match switched {
                Switched::Fast => settings.speed = (!on).then(|| FAST_SPEED.to_owned()),
                Switched::Ultracode => settings.ultracode = (!on).then_some(true),
            });
            menu.item(
                PopupMenuItem::element(move |_, _| switch_row(switched, hint.clone(), on))
                    .icon(switched.glyph())
                    .accessibility_label(switched.name())
                    .on_click(move |_, _, cx| press(String::new(), cx)),
            )
        })
    }

    /// The effort as a slider, which stands in the middle and says so while none is set.
    fn effort(
        &self,
        menu: PopupMenu,
        efforts: Vec<ChatChoice>,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let last = efforts.len() - 1;
        let set = self.settings.effort.as_ref();
        let set = set.and_then(|id| efforts.iter().position(|choice| choice.id == *id));
        let at = set.unwrap_or(last / 2) as f32;
        let slider = cx.new(|_| SliderState::new().max(last as f32).default_value(at));
        let set = Rc::new(Cell::new(set.is_some()));
        let (index, shown) = (self.index, slider.downgrade());
        let _ = self.owner.update(cx, |this, _| {
            let form = this.experts.form.as_mut();
            if let Some(role) = form.and_then(|form| form.roles.get_mut(index)) {
                role.effort = Some(shown);
            }
        });
        let choose = self.change(|settings, id| settings.effort = Some(id));
        let (moved, stops) = (set.clone(), efforts.clone());
        cx.subscribe(&slider, move |_, _, event: &SliderEvent, cx| {
            moved.set(true);
            if let SliderEvent::Release(at) = event {
                choose(stops[at.end() as usize].id.clone(), cx);
            }
            cx.notify();
        })
        .detach();
        let (names, at) = (efforts.clone(), slider.clone());
        let name = PopupMenuItem::element(move |_, cx| {
            let at = at.read(cx).value().end() as usize;
            let name = match set.get() {
                true => names[at].label.clone().into(),
                false => t!("experts.role.follows_cli").into(),
            };
            effort_name(name, cx)
        });
        let slider = PopupMenuItem::element(move |_, cx| effort_slider(&efforts, &slider, cx));
        menu.separator()
            .item(name.icon(Glyph::Brain).disabled(true))
            .item(slider.disabled(true))
            .item(PopupMenuItem::element(|_, _| effort_ends()).disabled(true))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would shadow the standard one.
    use super::{model_text, with_model};
    use condr_core::RoleSettings;
    use condr_core::chat::{ChatChoice, ChatModel, ChatOffer, FAST_SPEED};

    fn choice(id: &str) -> ChatChoice {
        ChatChoice {
            id: id.into(),
            label: id.to_uppercase(),
            description: None,
        }
    }

    #[test]
    fn another_model_keeps_only_what_it_has_too() {
        let model = |id: &str, efforts: &[&str], speeds: &[&str]| ChatModel {
            id: id.into(),
            label: id.to_uppercase(),
            description: None,
            efforts: efforts.iter().map(|id| choice(id)).collect(),
            speeds: speeds.iter().map(|id| choice(id)).collect(),
            takes_images: false,
        };
        let offer = ChatOffer {
            models: vec![
                model("big", &["low", "high"], &[FAST_SPEED]),
                model("small", &["low"], &[]),
            ],
            ..ChatOffer::default()
        };
        let settings = RoleSettings {
            mode: Some("plan".into()),
            model: Some("big".into()),
            effort: Some("high".into()),
            speed: Some(FAST_SPEED.into()),
            ultracode: Some(true),
        };
        assert_eq!(
            model_text(&settings, Some(&offer)).as_deref(),
            Some("BIG · HIGH")
        );
        assert_eq!(
            model_text(&settings, None).as_deref(),
            Some("big · high"),
            "by its id until the CLI has said"
        );
        let small = with_model(&settings, "small".into(), &offer);
        assert_eq!((&small.effort, &small.speed), (&None, &None));
        assert_eq!(small.mode, settings.mode);
        let big = with_model(&settings, "big".into(), &offer);
        assert_eq!(big, settings);
    }
}
