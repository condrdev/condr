//! What an Agent offers over ACP and uses now: its modes, models and efforts, from
//! `configOptions` or the older `modes` and `models`, and its commands (ADR 0115).

use crate::server::chats::adapter::Settings;
use crate::server::chats::entries::text;
use condr_core::chat::{ChatAbilities, ChatChoice, ChatCommand, ChatModel, ChatOffer};
use serde_json::{Value, json};

/// Condr's own, the same for every Agent.
const OWN: &[&str] = &["clear", "model", "effort"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Setting {
    /// First, since a model or an effort may go with it.
    Mode,
    Model,
    /// After the model, whose efforts are its own.
    Effort,
}

impl Setting {
    /// The category its option has.
    fn category(self) -> &'static str {
        match self {
            Self::Mode => "mode",
            Self::Model => "model",
            Self::Effort => "thought_level",
        }
    }
}

/// What is set, in the order it is to be told.
pub(super) fn each(settings: &Settings) -> impl Iterator<Item = (Setting, String)> {
    let set = [
        (Setting::Mode, &settings.mode),
        (Setting::Model, &settings.model),
        (Setting::Effort, &settings.effort),
    ];
    let set = set.map(|(setting, value)| value.clone().map(|value| (setting, value)));
    set.into_iter().flatten()
}

#[derive(Default)]
pub(super) struct InUse {
    options: Vec<Value>,
    modes: Value,
    models: Value,
    commands: Vec<ChatCommand>,
    compacts: bool,
    pub(super) takes_images: bool,
}

impl InUse {
    /// The answer that opened the conversation, or changed a setting.
    pub(super) fn answered(&mut self, answer: &Value) {
        self.told_options(&answer["configOptions"]);
        for (mine, key) in [(&mut self.modes, "modes"), (&mut self.models, "models")] {
            if answer[key].is_object() {
                mine.clone_from(&answer[key]);
            }
        }
    }

    pub(super) fn told_options(&mut self, options: &Value) {
        if let Some(options) = options.as_array() {
            self.options.clone_from(options);
        }
    }

    /// `value` was taken, by an answer that may not say so, or is told of in passing.
    pub(super) fn now(&mut self, setting: Setting, value: &str) {
        let category = setting.category();
        for option in &mut self.options {
            if option["category"] == category {
                option["currentValue"] = value.into();
            }
        }
        match setting {
            Setting::Mode if self.modes.is_object() => self.modes["currentModeId"] = value.into(),
            Setting::Model if self.models.is_object() => {
                self.models["currentModelId"] = value.into();
            }
            _ => {}
        }
    }

    pub(super) fn told_commands(&mut self, commands: &Value) {
        let commands = commands.as_array().into_iter().flatten();
        let commands = commands.map(|command| ChatCommand {
            name: text(command, "name").to_owned(),
            description: said(command, "description"),
            hint: said(&command["input"], "hint"),
        });
        let commands: Vec<_> = commands.collect();
        self.compacts = commands.iter().any(|command| command.name == "compact");
        self.commands = commands
            .into_iter()
            .filter(|command| !OWN.contains(&command.name.as_str()))
            .collect();
    }

    fn option(&self, setting: Setting) -> Option<&Value> {
        let category = setting.category();
        let known = |option: &&Value| option["category"] == category && option["type"] == "select";
        self.options.iter().find(known)
    }

    /// The request that sets it; `None` where the Agent has no such setting.
    pub(super) fn change(
        &self,
        session: &str,
        setting: Setting,
        value: &str,
    ) -> Option<(&'static str, Value)> {
        if let Some(option) = self.option(setting) {
            let params = json!({
                "sessionId": session,
                "configId": option["id"],
                "value": value,
            });
            return Some(("session/set_config_option", params));
        }
        match setting {
            Setting::Mode if self.modes.is_object() => Some((
                "session/set_mode",
                json!({ "sessionId": session, "modeId": value }),
            )),
            Setting::Model if self.models.is_object() => Some((
                "session/set_model",
                json!({ "sessionId": session, "modelId": value }),
            )),
            _ => None,
        }
    }

    pub(super) fn report(&self) -> Settings {
        let current = |setting: Setting, older: &Value| {
            let option = self.option(setting).map(|option| &option["currentValue"]);
            option.unwrap_or(older).as_str().map(str::to_owned)
        };
        Settings {
            mode: current(Setting::Mode, &self.modes["currentModeId"]),
            model: current(Setting::Model, &self.models["currentModelId"]),
            effort: current(Setting::Effort, &Value::Null),
        }
    }

    pub(super) fn offer(&self, switches: bool) -> ChatOffer {
        let older = |choices: &Value, id: &str| -> Vec<ChatChoice> {
            let choices = choices.as_array().into_iter().flatten();
            choices.map(|value| choice(value, id)).collect()
        };
        let modes = match self.option(Setting::Mode) {
            Some(option) => choices(option),
            None => older(&self.modes["availableModes"], "id"),
        };
        let models = match self.option(Setting::Model) {
            Some(option) => choices(option),
            None => older(&self.models["availableModels"], "modelId"),
        };
        let efforts = self.option(Setting::Effort).map(choices);
        let efforts = efforts.unwrap_or_default();
        let model = self.report().model;
        ChatOffer {
            abilities: ChatAbilities {
                // Undefined in ACP, and Agents differ.
                steer: false,
                compact: self.compacts,
                // The adapter sends it on, once the Turn is over.
                deny_reason: true,
                switch: switches,
            },
            modes,
            models: models
                .into_iter()
                .map(|choice| ChatModel {
                    // An Agent tells only those of the model it uses.
                    efforts: if Some(&choice.id) == model.as_ref() {
                        efforts.clone()
                    } else {
                        Vec::new()
                    },
                    id: choice.id,
                    label: choice.label,
                    description: choice.description,
                    takes_images: self.takes_images,
                })
                .collect(),
            commands: self.commands.clone(),
        }
    }

    /// The tokens the model in use takes, where its description has them at `pointer`.
    pub(super) fn model_tokens(&self, pointer: &str) -> Option<u64> {
        let used = self.report().model?;
        let mut models = self.models["availableModels"].as_array()?.iter();
        let model = models.find(|model| model["modelId"] == *used)?;
        model.pointer(pointer)?.as_u64()
    }
}

/// A select's options, whose groups are not shown.
fn choices(option: &Value) -> Vec<ChatChoice> {
    let mut found = Vec::new();
    for value in option["options"].as_array().into_iter().flatten() {
        match value["options"].as_array() {
            Some(group) => found.extend(group.iter().map(|value| choice(value, "value"))),
            None => found.push(choice(value, "value")),
        }
    }
    found
}

fn choice(value: &Value, id: &str) -> ChatChoice {
    let id = text(value, id);
    ChatChoice {
        id: id.to_owned(),
        label: said(value, "name").unwrap_or_else(|| id.to_owned()),
        description: said(value, "description"),
    }
}

fn said(value: &Value, key: &str) -> Option<String> {
    let text = text(value, key);
    (!text.is_empty()).then(|| text.to_owned())
}
