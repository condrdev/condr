//! The menus in the composer's row of buttons (ADR 0115): what can be added, the Agent of an
//! empty Chat, the model with its effort, a slider, and what it can be asked for beside that,
//! switches, the mode, and how much of the context is
//! used.

use super::completion::Completes as _;
use super::composer::Composes as _;
use super::device::BY;
use super::host::Host;
use super::view::ChatView;
use crate::widgets::agent_menu::agent_menu;
use crate::widgets::dropdown::capped_dropdown;
use crate::widgets::icons::agent_mark;
use condr_core::AgentKind;
use condr_core::chat::{
    ChatAbilities, ChatChoice, ChatCommand, ChatModel, ContextUse, FAST_COMMAND, FAST_SPEED,
    MessagePart, STANDARD_SPEED,
};
use condr_core::protocol::{ChatChange, ChatRequest};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::base::actions::{SelectLast, SelectLeft, SelectRight, SelectUp};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

/// The share of the context, in percent, from which the ring warns, and then alarms.
const CONTEXT_WARNS: f32 = 70.;
const CONTEXT_ALARMS: f32 = 90.;

/// The open menu of the model and its effort, or of the models alone.
pub(super) struct Menu {
    popup: Entity<PopupMenu>,
    /// Stands on the effort's place among those of the model.
    effort: Option<Entity<SliderState>>,
    /// The switch just pressed, by how many rows are under it: Kit closes a menu with the row
    /// that was chosen, and this one stays.
    pressed: Option<usize>,
    _subscriptions: Vec<Subscription>,
}

/// What a menu changes of the Chat.
#[derive(Clone)]
enum Change {
    Agent(AgentKind),
    Mode(String),
    Model(String),
    Effort(String),
    Switch(Switched, bool),
}

/// What the model's menu has a switch for.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::app) enum Switched {
    Fast,
    Ultracode,
}

impl Switched {
    pub(in crate::app) fn glyph(self) -> Glyph {
        match self {
            Self::Fast => Glyph::Zap,
            Self::Ultracode => Glyph::Workflow,
        }
    }

    pub(in crate::app) fn name(self) -> SharedString {
        match self {
            Self::Fast => t!("chat.picker.fast").into(),
            Self::Ultracode => "Ultracode".into(),
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Fast => "chat-fast",
            Self::Ultracode => "chat-ultracode",
        }
    }
}

impl ChatView {
    fn change(&mut self, change: Change, cx: &mut Context<Self>) {
        let mut request = ChatChange {
            pane: self.pane,
            agent: None,
            mode: None,
            model: None,
            effort: None,
            speed: None,
            ultracode: None,
            by: BY,
        };
        match change {
            Change::Agent(agent) => request.agent = Some(agent),
            Change::Mode(id) => request.mode = Some(id),
            Change::Model(id) => request.model = Some(id),
            Change::Effort(id) => request.effort = Some(id),
            Change::Switch(Switched::Fast, on) => {
                let speed = if on { FAST_SPEED } else { STANDARD_SPEED };
                request.speed = Some(speed.to_owned());
            }
            Change::Switch(Switched::Ultracode, on) => request.ultracode = Some(on),
        }
        self.ask(ChatRequest::SetChat(request), cx);
    }

    /// The model the CLI says it uses, as its offer describes it.
    pub(super) fn current_model(&self) -> Option<&ChatModel> {
        let id = self.model.state().model.as_ref()?;
        self.model
            .offer()
            .models
            .iter()
            .find(|model| model.id == *id)
    }

    fn switches(&self) -> Vec<(Switched, SharedString)> {
        switches(self.current_model(), self.model.offer().abilities)
    }

    pub(super) fn is_on(&self, switched: Switched) -> bool {
        let state = self.model.state();
        match switched {
            Switched::Fast => state.speed.as_deref() == Some(FAST_SPEED),
            Switched::Ultracode => state.ultracode,
        }
    }

    /// The menu's switch was chosen, `under` it so many rows.
    fn press(&mut self, switched: Switched, under: usize, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.composer.menu {
            menu.pressed = Some(under);
        }
        self.change(Change::Switch(switched, !self.is_on(switched)), cx);
    }

    /// Opens the menu that `text` alone names; whether it does.
    pub(super) fn open_menu_for(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let opens = match text {
            "/model" | "/effort" => !self.model.offer().models.is_empty(),
            "/fast" => self.takes_fast(),
            _ => false,
        };
        if opens {
            self.open_model_menu(text != "/model", window, cx);
        }
        opens
    }

    /// Whether `/fast` is Condr's here: the model has Fast mode, and the Agent no command of
    /// that name.
    pub(super) fn takes_fast(&self) -> bool {
        let own = |command: &ChatCommand| command.name == FAST_COMMAND;
        self.current_model().and_then(ChatModel::fast).is_some()
            && !self.model.offer().commands.iter().any(own)
    }

    /// `whole`, the effort as a slider and the switches, where there are any, and the models
    /// one step further in; else the models themselves.
    fn open_model_menu(&mut self, whole: bool, window: &mut Window, cx: &mut Context<Self>) {
        let switches = if whole { self.switches() } else { Vec::new() };
        let offer = self.model.offer();
        let state = self.model.state();
        let models: Vec<ChatChoice> = offer
            .models
            .iter()
            .map(|model| ChatChoice {
                id: model.id.clone(),
                label: model.label.clone(),
                description: model.description.clone(),
            })
            .collect();
        let efforts = self
            .current_model()
            .map(|model| model.efforts.clone())
            .unwrap_or_default();
        let current = state.model.clone();
        let name = self.current_model().map(|model| model.label.clone());
        let name = name.unwrap_or_else(|| t!("chat.picker.model").into());
        let effort = (whole && efforts.len() > 1).then(|| {
            let chosen = |choice: &ChatChoice| Some(&choice.id) == state.effort.as_ref();
            let at = efforts.iter().position(chosen).unwrap_or(0);
            let last = efforts.len() - 1;
            cx.new(|_| SliderState::new().max(last as f32).default_value(at as f32))
        });
        let view = cx.weak_entity();
        let (slider, stops) = (effort.clone(), efforts.clone());
        let popup = PopupMenu::build(window, cx, move |menu, window, cx| {
            let switch_view = view.clone();
            let list = move |menu: PopupMenu| {
                choices(
                    menu,
                    &models,
                    current.as_deref(),
                    changes(&view, Change::Model),
                )
            };
            if slider.is_none() && switches.is_empty() {
                return list(menu.label(t!("chat.picker.model")));
            }
            let menu = menu
                .min_w(rems(16.).to_pixels(window.rem_size()))
                .submenu_with_icon(
                    Some(Glyph::Box.into()),
                    name.clone(),
                    window,
                    cx,
                    move |menu, _, _| list(menu),
                );
            let menu = menu.when_some(slider, |menu, slider| {
                // They are no items to choose, though they stand among them.
                let (names, at) = (stops.clone(), slider.clone());
                let effort = PopupMenuItem::element(move |_, cx| {
                    let at = at.read(cx).value().end() as usize;
                    effort_name(names[at].label.clone().into(), cx)
                });
                let slider =
                    PopupMenuItem::element(move |_, cx| effort_slider(&stops, &slider, cx));
                menu.separator()
                    .item(effort.icon(Glyph::Brain).disabled(true))
                    .item(slider.disabled(true))
                    .item(PopupMenuItem::element(|_, _| effort_ends()).disabled(true))
            });
            let last = switches.len();
            let rows = switches.into_iter().enumerate();
            let rows = rows
                .map(|(at, (switched, hint))| switch(switched, hint, last - at - 1, &switch_view));
            let menu = menu.when(last > 0, PopupMenu::separator);
            rows.fold(menu, PopupMenu::item)
        });
        popup.focus_handle(cx).focus(window, cx);
        let dismissed = cx.subscribe_in(&popup, window, |this, _, _: &DismissEvent, window, cx| {
            if let Some(menu) = &mut this.composer.menu
                && let Some(under) = menu.pressed.take()
            {
                menu.popup.focus_handle(cx).focus(window, cx);
                window.dispatch_action(Box::new(SelectLast), cx);
                for _ in 0..under {
                    window.dispatch_action(Box::new(SelectUp), cx);
                }
                return;
            }
            this.composer.menu = None;
            this.composer.input.focus_handle(cx).focus(window, cx);
            cx.notify();
        });
        // Only where it comes to rest: a drag passes over the others.
        let rested = effort.as_ref().map(|slider| {
            cx.subscribe(slider, move |this, _, event: &SliderEvent, cx| {
                let SliderEvent::Release(at) = event else {
                    return;
                };
                let chosen = &efforts[at.end() as usize].id;
                if Some(chosen) != this.model.state().effort.as_ref() {
                    this.change(Change::Effort(chosen.clone()), cx);
                }
            })
        });
        self.composer.menu = Some(Menu {
            popup,
            effort,
            pressed: None,
            _subscriptions: [dismissed].into_iter().chain(rested).collect(),
        });
        cx.notify();
    }

    /// Moves the effort by one with `Left` and `Right`, which a menu of models has no use for.
    fn step_effort(&mut self, by: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slider) = self.composer.menu.as_ref().and_then(|m| m.effort.as_ref()) else {
            return;
        };
        slider.update(cx, |slider, cx| {
            let had = slider.value().end();
            let to = (had + by).clamp(slider.min_value(), slider.max_value());
            if to != had {
                slider.set_value(to, window, cx);
                cx.emit(SliderEvent::Release(to.into()));
            }
        });
    }

    /// What the message goes to and how, between the buttons at the composer's ends.
    pub(super) fn render_choices(&self, cx: &mut Context<Self>) -> Div {
        let offer = self.model.offer();
        let state = self.model.state();
        let label = |choices: &[ChatChoice], id: &str| {
            choices
                .iter()
                .find(|choice| choice.id == id)
                .map_or_else(|| id.to_owned(), |choice| choice.label.clone())
        };
        let muted = cx.theme().muted_foreground;
        let mode = state.mode.as_deref().map(|id| {
            let (modes, current) = (offer.modes.clone(), id.to_owned());
            let view = cx.weak_entity();
            Button::new("chat-mode")
                .debug_selector(|| "chat-mode".into())
                .ghost()
                .small()
                .text_color(muted)
                .icon(Glyph::Shield)
                .label(label(&offer.modes, id))
                .tooltip(t!("chat.picker.mode"))
                .disabled(modes.is_empty())
                .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                    choices(menu, &modes, Some(&current), changes(&view, Change::Mode))
                })
        });
        let model = state.model.as_deref().map(|id| {
            let current = self.current_model();
            let name = current.map_or(id, |model| &model.label);
            let effort = state
                .effort
                .as_deref()
                .map(|id| label(current.map_or(&[], |model| model.efforts.as_slice()), id));
            let text = match effort {
                Some(effort) => format!("{name} · {effort}"),
                None => name.to_owned(),
            };
            let button = Button::new("chat-model")
                .debug_selector(|| "chat-model".into())
                .ghost()
                .small()
                .text_color(muted)
                .label(text)
                .children(self.switches().into_iter().filter_map(|(switched, _)| {
                    let mark = Icon::new(switched.glyph()).size_3p5();
                    let id = match switched {
                        Switched::Fast => "chat-fast-on",
                        Switched::Ultracode => "chat-ultracode-on",
                    };
                    let mark = div().flex_none().debug_selector(|| id.into()).child(mark);
                    self.is_on(switched).then_some(mark)
                }))
                .tooltip(t!("chat.picker.model"))
                .disabled(offer.models.is_empty());
            self.model_popover(button, cx)
        });
        // A long name beside it leaves each at least its icon.
        let capped = |button: AnyElement| capped_dropdown(button).min_w(rems(2.));
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .when(self.picks_agent(), |this| {
                this.child(capped(self.render_agent_picker(cx)))
            })
            .children(model.map(|button| capped(button.into_any_element())))
            .children(mode.map(|button| capped(button.into_any_element())))
            .child(div().flex_1())
            .children(
                state
                    .context
                    .map(|context| self.render_context(context, cx)),
            )
    }

    fn model_popover(&self, button: Button, cx: &mut Context<Self>) -> Popover {
        let popup = self.composer.menu.as_ref().map(|menu| menu.popup.clone());
        let (view, content) = (cx.weak_entity(), cx.weak_entity());
        Popover::new("chat-model-menu")
            .appearance(false)
            .overlay_closable(false)
            .anchor(Anchor::BottomLeft)
            .trigger(button)
            .open(popup.is_some())
            // Opened by a command it takes the keyboard on its next frame, for the menu.
            .when_some(popup.as_ref(), |this, popup| {
                this.track_focus(&popup.focus_handle(cx))
            })
            .on_open_change(move |open, window, cx| {
                let _ = view.update(cx, |this, cx| {
                    if *open {
                        this.open_model_menu(true, window, cx);
                    } else {
                        this.composer.menu = None;
                        cx.notify();
                    }
                });
            })
            .content(move |_, _, _| {
                let step = |by: f32| {
                    let view = content.clone();
                    move |window: &mut Window, cx: &mut App| {
                        let _ = view.update(cx, |this, cx| this.step_effort(by, window, cx));
                    }
                };
                let (less, more) = (step(-1.), step(1.));
                div()
                    .on_action(move |_: &SelectLeft, window, cx| less(window, cx))
                    .on_action(move |_: &SelectRight, window, cx| more(window, cx))
                    .children(popup.clone())
            })
    }

    /// Whether its Agent can still be another. A Member's is its Role's.
    pub(super) fn picks_agent(&self) -> bool {
        self.model.state().empty && self.is_empty() && self.facts.group.is_none()
    }

    /// Which Agent an empty Chat is for; its first message fixes it. Those the Device lacks
    /// are a step further in, only to be seen.
    pub(super) fn render_agent_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.facts.agent;
        let agents = self.facts.agents.clone();
        let view = cx.weak_entity();
        let (owner, chosen_owner) = (self.owner.clone(), self.owner.clone());
        let key = self.key;
        let muted = cx.theme().muted_foreground;
        Button::new("chat-agent")
            .debug_selector(|| "chat-agent".into())
            .ghost()
            .small()
            .text_color(muted)
            .icon(agent_mark(current, muted))
            .label(current.label())
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, window, cx| {
                let (view, owner) = (view.clone(), chosen_owner.clone());
                let choose = move |agent: AgentKind, cx: &mut App| {
                    let _ = view.update(cx, |this, cx| this.change(Change::Agent(agent), cx));
                    let _ = owner.update(cx, |app, cx| {
                        app.remember(cx, |state| state.chat_agent = Some(agent));
                    });
                };
                agent_menu(menu, &agents, current, choose, window, cx)
            })
            // One installed meanwhile is there to choose.
            .on_open_change(move |open, _, cx| {
                if *open {
                    let _ = owner.update(cx, |app, _| app.ask_chat_agents(key));
                }
            })
            .into_any_element()
    }

    /// The ring that fills as the context does, and says how much on a click.
    fn render_context(&self, context: ContextUse, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let share = context_share(context);
        let color = if share >= CONTEXT_ALARMS {
            theme.danger
        } else if share >= CONTEXT_WARNS {
            theme.warning
        } else {
            theme.muted_foreground
        };
        let used = t!(
            "chat.context.used",
            used = tokens_text(context.used),
            total = tokens_text(context.total),
            percent = share.round()
        );
        let compact = self.model.offer().abilities.compact;
        let view = cx.weak_entity();
        Button::new("chat-context")
            .debug_selector(|| "chat-context".into())
            .flex_none()
            .ghost()
            .small()
            .accessibility_label(used.clone())
            .child(
                ProgressCircle::new("chat-context-ring")
                    .size(rems(1.))
                    .color(color)
                    .value(share),
            )
            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                let view = view.clone();
                menu.label(used.clone()).when(compact, |menu| {
                    menu.item(PopupMenuItem::new(t!("chat.context.compact")).on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                let command = MessagePart::Text("/compact".into());
                                this.send(vec![command], false, cx);
                            });
                        },
                    ))
                })
            })
            .into_any_element()
    }
}

/// What can be added to a message, in a Chat or a group chat.
pub(super) trait Adds: Host {
    /// What can be added to the message.
    fn render_add(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.weak_entity();
        let empty = self.composer().is_empty(cx);
        let commands = !self.commands().is_empty();
        Button::new("chat-add")
            .debug_selector(|| "chat-add".into())
            .ghost()
            .rounded(px(999.))
            .icon(IconName::Plus)
            .tooltip(t!("chat.composer.add"))
            .accessibility_label(t!("chat.composer.add"))
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                let on = |act: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                    let view = view.clone();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        let _ = view.update(cx, |this, cx| act(this, window, cx));
                    }
                };
                menu.item(
                    PopupMenuItem::new(t!("chat.composer.add_files"))
                        .icon(Glyph::Paperclip)
                        .on_click(on(Self::pick_files)),
                )
                .item(
                    PopupMenuItem::new(t!("chat.composer.add_reference"))
                        .icon(Glyph::AtSign)
                        .on_click(on(|this, window, cx| this.type_sign("@", window, cx))),
                )
                .when(commands, |menu| {
                    menu.item(
                        PopupMenuItem::new(t!("chat.composer.add_command"))
                            .icon(Glyph::SquareSlash)
                            .disabled(!empty)
                            .on_click(on(|this, window, cx| this.type_sign("/", window, cx))),
                    )
                })
            })
            .into_any_element()
    }

    /// Types what opens a list, and has it open.
    fn type_sign(&mut self, sign: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.composer().input.update(cx, |input, cx| {
            let text = input.value();
            let apart = text[..input.cursor()]
                .chars()
                .next_back()
                .is_none_or(char::is_whitespace);
            if !apart {
                input.insert(" ", window, cx);
            }
            input.insert(sign.to_owned(), window, cx);
        });
        let focus = self.composer().input.focus_handle(cx);
        window.defer(cx, move |window, cx| focus.focus(window, cx));
        self.sync_completion(cx);
        cx.notify();
    }

    fn pick_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(t!("chat.composer.add").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picked.await {
                let _ = this.update(cx, |this, cx| this.take_files(paths, cx));
            }
        })
        .detach();
    }
}

impl<H: Host> Adds for H {}

/// The switches that an Agent with `abilities` has with `model`, and what each does.
pub(in crate::app) fn switches(
    model: Option<&ChatModel>,
    abilities: ChatAbilities,
) -> Vec<(Switched, SharedString)> {
    // The Agent's own words, where it has any.
    let fast = model.and_then(ChatModel::fast);
    let fast = fast.map(|speed| match &speed.description {
        Some(description) => description.clone().into(),
        None => t!("chat.picker.fast_hint").into(),
    });
    let ultracode = abilities.ultracode;
    let ultracode = ultracode.then(|| t!("chat.picker.ultracode_hint").into());
    let fast = fast.map(|hint| (Switched::Fast, hint));
    let ultracode = ultracode.map(|hint| (Switched::Ultracode, hint));
    fast.into_iter().chain(ultracode).collect()
}

/// Has the Chat change as `change` says of the one chosen.
fn changes(
    view: &WeakEntity<ChatView>,
    change: fn(String) -> Change,
) -> impl Fn(String, &mut App) + Clone + 'static {
    let view = view.clone();
    move |id, cx| {
        let _ = view.update(cx, |this, cx| this.change(change(id), cx));
    }
}

/// `choices` as items, the one `current` names checked.
pub(in crate::app) fn choices(
    menu: PopupMenu,
    choices: &[ChatChoice],
    current: Option<&str>,
    choose: impl Fn(String, &mut App) + Clone + 'static,
) -> PopupMenu {
    choices.iter().fold(menu, |menu, choice| {
        let (choose, id) = (choose.clone(), choice.id.clone());
        menu.item(
            PopupMenuItem::new(choice.label.clone())
                .checked(current == Some(choice.id.as_str()))
                .on_click(move |_, _, cx| choose(id.clone(), cx)),
        )
    })
}

/// A row that switches `switched` and says on hover what that does, `under` it so many others.
fn switch(
    switched: Switched,
    hint: SharedString,
    under: usize,
    view: &WeakEntity<ChatView>,
) -> PopupMenuItem {
    let (shown, pressed) = (view.clone(), view.clone());
    PopupMenuItem::element(move |_, cx| {
        let on = shown
            .upgrade()
            .is_some_and(|view| view.read(cx).is_on(switched));
        switch_row(switched, hint.clone(), on)
    })
    .icon(switched.glyph())
    .accessibility_label(switched.name())
    .on_click(move |_, _, cx| {
        let _ = pressed.update(cx, |this, cx| this.press(switched, under, cx));
    })
}

/// What `switched` is and whether it is on. The row is what is pressed.
pub(in crate::app) fn switch_row(switched: Switched, hint: SharedString, on: bool) -> AnyElement {
    h_flex()
        .id(switched.id())
        .debug_selector(move || switched.id().into())
        .w_full()
        .justify_between()
        .gap_2()
        .child(switched.name())
        .child(
            Switch::new((switched.id(), 0_usize))
                .checked(on)
                .small()
                .tab_stop(false)
                .accessibility_label(switched.name()),
        )
        .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
        .into_any_element()
}

/// The effort by its name.
pub(in crate::app) fn effort_name(name: SharedString, cx: &App) -> Div {
    h_flex()
        .w_full()
        .justify_between()
        .gap_2()
        .child(t!("chat.picker.effort"))
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_color(cx.theme().popover_foreground)
                .child(name),
        )
}

/// A row of the model's menu from edge to edge, though Kit keeps room for the icons of others
/// at its left. It takes no height of its own, so it holds one line.
fn whole_row() -> Div {
    h_flex().absolute().left_0().right_0()
}

/// A slider with a stop for each of `efforts`.
pub(in crate::app) fn effort_slider(
    efforts: &[ChatChoice],
    slider: &Entity<SliderState>,
    cx: &App,
) -> Div {
    let last = efforts.len() - 1;
    // Between the ends, which show by themselves.
    let stop = |at: usize| {
        div()
            .absolute()
            .left(relative(at as f32 / last as f32))
            .ml(rems(-0.125))
            .size(rems(0.25))
            .rounded_full()
            .bg(cx.theme().muted_foreground)
    };
    // Room at both ends for half of the thumb.
    whole_row().px(rems(0.5)).child(
        h_flex()
            .debug_selector(|| "chat-effort".into())
            .flex_1()
            .relative()
            .children((1..last).map(stop))
            .child(Slider::new(slider).accessibility_label(t!("chat.picker.effort"))),
    )
}

/// What the slider's ends stand for.
pub(in crate::app) fn effort_ends() -> Div {
    whole_row()
        .justify_between()
        .text_xs()
        .child(t!("chat.picker.faster"))
        .child(t!("chat.picker.smarter"))
}

fn context_share(context: ContextUse) -> f32 {
    if context.total == 0 {
        return 0.;
    }
    (context.used as f64 / context.total as f64 * 100.).min(100.) as f32
}

/// `76k`, `1.2M`.
fn tokens_text(tokens: u64) -> String {
    match tokens {
        0..1_000 => tokens.to_string(),
        1_000..1_000_000 => format!("{}k", tokens / 1_000),
        _ => {
            let tenths = tokens / 100_000;
            if tenths.is_multiple_of(10) {
                format!("{}M", tenths / 10)
            } else {
                format!("{}.{}M", tenths / 10, tenths % 10)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would shadow the standard one.
    use super::{context_share, tokens_text};
    use condr_core::chat::ContextUse;

    #[test]
    fn the_context_is_told_in_round_numbers() {
        assert_eq!(tokens_text(840), "840");
        assert_eq!(tokens_text(76_400), "76k");
        assert_eq!(tokens_text(1_000_000), "1M");
        assert_eq!(tokens_text(1_250_000), "1.2M");
        let share = |used, total| context_share(ContextUse { used, total });
        assert_eq!(share(76_000, 200_000), 38.);
        assert_eq!(share(300_000, 200_000), 100.);
        assert_eq!(share(5, 0), 0.);
    }
}
