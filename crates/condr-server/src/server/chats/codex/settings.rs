//! Codex's modes, models and commands as a Chat offers them, and what it reports in use
//! (ADR 0115).

use super::wire::{CollaborationMode, Model, Opened, Skill, ThreadSettings};
use crate::server::chats::adapter::Settings;
use condr_core::chat::{
    ChatAbilities, ChatChoice, ChatCommand, ChatModel, ChatOffer, FAST_SPEED, STANDARD_SPEED,
};
use serde_json::{Value, json};

/// A mode of the terminal's `/permissions`: what it is called there, and what it sets.
struct Preset {
    id: &'static str,
    label: &'static str,
    description: &'static str,
    profile: &'static str,
    approvals: &'static str,
    reviewer: &'static str,
}

const PRESETS: &[Preset] = &[
    Preset {
        id: "ask-for-approval",
        label: "Ask for approval",
        description: "Read and edit workspace files and run commands, with approval required for internet access or edits outside the workspace",
        profile: ":workspace",
        approvals: "on-request",
        reviewer: "user",
    },
    Preset {
        id: "approve-for-me",
        label: "Approve for me",
        description: "Only ask for actions detected as potentially unsafe",
        profile: ":workspace",
        approvals: "on-request",
        reviewer: "auto_review",
    },
    Preset {
        id: "full-access",
        label: "Full Access",
        description: "Use with caution: Codex can edit files outside this workspace and access the internet without approval",
        profile: ":danger-full-access",
        approvals: "never",
        reviewer: "user",
    },
    Preset {
        id: "read-only",
        label: "Read Only",
        description: "Read workspace files, with approval required for edits or internet access",
        profile: ":read-only",
        approvals: "on-request",
        reviewer: "user",
    },
];

/// What `codex` in a terminal takes for `settings`. The modes without a preset, planning and
/// the user's own mix, have no arguments: its record carries them.
pub(super) fn in_terminal(settings: &Settings) -> Vec<String> {
    let mut args = Vec::new();
    let mut add = |flag: &str, value: String| args.extend([flag.to_owned(), value]);
    if let Some(model) = &settings.model {
        add("-m", model.clone());
    }
    if let Some(effort) = &settings.effort {
        add("-c", format!("model_reasoning_effort={effort}"));
    }
    if let Some(speed) = &settings.speed {
        add("-c", format!("service_tier={}", tier(speed)));
    }
    let mode = settings.mode.as_deref();
    if let Some(preset) = PRESETS.iter().find(|preset| Some(preset.id) == mode) {
        let sandbox = match preset.profile.trim_start_matches(':') {
            "workspace" => "workspace-write",
            same => same,
        };
        add("-s", sandbox.to_owned());
        add("-a", preset.approvals.to_owned());
        add("-c", format!("approvals_reviewer={}", preset.reviewer));
    }
    args
}

/// What Codex calls a speed.
fn tier(speed: &str) -> &str {
    match speed {
        STANDARD_SPEED => "default",
        FAST_SPEED => "priority",
        other => other,
    }
}

fn speed(tier: &str) -> &str {
    match tier {
        "default" => STANDARD_SPEED,
        // As its own settings may name it.
        "priority" | "fast" => FAST_SPEED,
        other => other,
    }
}

const PLAN: &str = "plan";
const CUSTOM: &str = "custom";

/// What Codex may do unasked, as it reports it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Access {
    profile: Option<String>,
    sandbox: Value,
    approvals: Value,
    reviewer: String,
}

impl Access {
    fn new(
        profile: Option<super::wire::Profile>,
        sandbox: Value,
        approvals: Value,
        reviewer: Option<String>,
    ) -> Self {
        Self {
            profile: profile.map(|profile| profile.id),
            sandbox,
            approvals,
            reviewer: reviewer.unwrap_or_else(|| "user".to_owned()),
        }
    }

    /// The mode this is, when it is one of the terminal's.
    fn preset(&self) -> Option<&'static Preset> {
        let profile = match &self.profile {
            Some(profile) => profile.as_str(),
            // Set by the older settings, which have no name for it.
            None => match self.sandbox["type"].as_str()? {
                "readOnly" => ":read-only",
                "workspaceWrite" => ":workspace",
                "dangerFullAccess" => ":danger-full-access",
                _ => return None,
            },
        };
        PRESETS.iter().find(|preset| {
            preset.profile == profile
                && self.approvals == preset.approvals
                // Nothing is asked with full access, so who would answer says nothing.
                && (preset.approvals == "never" || self.reviewer == preset.reviewer)
        })
    }

    /// The user's own mix of settings, as a mode beside the terminal's.
    fn custom(&self) -> ChatChoice {
        let words = |value: &Value| match value {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        ChatChoice {
            id: CUSTOM.to_owned(),
            label: "Custom".to_owned(),
            description: Some(format!(
                "{}, {}",
                self.profile
                    .clone()
                    .unwrap_or_else(|| words(&self.sandbox["type"])),
                words(&self.approvals)
            )),
        }
    }
}

fn plans(mode: Option<&CollaborationMode>) -> bool {
    mode.is_some_and(|mode| mode.mode == PLAN)
}

#[derive(Default)]
pub(super) struct InUse {
    /// What the CLI's own settings came to, before this Chat changed any.
    own: Access,
    access: Access,
    planning: bool,
    model: Option<String>,
    effort: Option<String>,
    tier: Option<String>,
    pub(super) models: Option<Vec<Model>>,
    pub(super) skills: Option<Vec<Skill>>,
}

impl InUse {
    pub(super) fn opened(&mut self, opened: &Opened) {
        self.own = Access::new(
            opened.active_permission_profile.clone(),
            opened.sandbox.clone(),
            opened.approval_policy.clone(),
            opened.approvals_reviewer.clone(),
        );
        self.access = self.own.clone();
        // One that ended while it planned goes on planning.
        self.planning = plans(opened.collaboration_mode.as_ref());
        self.model = opened.model.clone();
        self.effort = opened.reasoning_effort.clone();
        self.tier = opened.service_tier.clone();
    }

    pub(super) fn updated(&mut self, settings: ThreadSettings) {
        self.access = Access::new(
            settings.active_permission_profile,
            settings.sandbox_policy,
            settings.approval_policy,
            settings.approvals_reviewer,
        );
        self.planning = plans(settings.collaboration_mode.as_ref());
        self.model = settings.model;
        self.effort = settings.effort;
        self.tier = settings.service_tier;
    }

    /// What is in use, by the offer's ids.
    pub(super) fn report(&self) -> Settings {
        let mode = match self.access.preset() {
            _ if self.planning => PLAN,
            Some(preset) => preset.id,
            None => CUSTOM,
        };
        // Codex names no effort and no tier when it is the model's own.
        let mut models = self.models.iter().flatten();
        let model = models.find(|model| Some(&model.model) == self.model.as_ref());
        let effort = model.and_then(|model| model.default_reasoning_effort.clone());
        let own_tier = model.and_then(|model| model.default_service_tier.as_deref());
        let tier = self.tier.as_deref().or(own_tier).unwrap_or("default");
        Settings {
            mode: Some(mode.to_owned()),
            model: self.model.clone(),
            effort: self.effort.clone().or(effort),
            speed: Some(speed(tier).to_owned()),
            ultracode: None,
        }
    }

    /// The parameters of `thread/settings/update` for `settings`; `None` for nothing to change.
    pub(super) fn change(&self, thread: &str, settings: &Settings) -> Option<Value> {
        let mut params = json!({ "threadId": thread });
        let mode = settings.mode.as_deref();
        let access = match mode {
            Some(CUSTOM) => {
                match &self.own.profile {
                    Some(profile) => params["permissions"] = json!(profile),
                    None => params["sandboxPolicy"] = self.own.sandbox.clone(),
                }
                Some((self.own.approvals.clone(), self.own.reviewer.clone()))
            }
            mode => PRESETS
                .iter()
                .find(|preset| Some(preset.id) == mode)
                .map(|preset| {
                    params["permissions"] = json!(preset.profile);
                    (json!(preset.approvals), preset.reviewer.to_owned())
                }),
        };
        if let Some((approvals, reviewer)) = &access {
            params["approvalPolicy"] = approvals.clone();
            params["approvalsReviewer"] = json!(reviewer);
        }
        if let Some(model) = &settings.model {
            params["model"] = json!(model);
        }
        if let Some(effort) = &settings.effort {
            params["effort"] = json!(effort);
        }
        if let Some(speed) = &settings.speed {
            params["serviceTier"] = json!(tier(speed));
        }
        let plan = mode == Some(PLAN);
        if plan != self.planning && (plan || access.is_some()) {
            params["collaborationMode"] = self.collaboration(plan, settings);
        }
        (params.as_object().map(serde_json::Map::len) > Some(1)).then_some(params)
    }

    /// Plan mode is one of two ways to work together, which carries the model with it.
    fn collaboration(&self, plan: bool, settings: &Settings) -> Value {
        json!({
            "mode": if plan { PLAN } else { "default" },
            "settings": {
                "model": settings.model.as_ref().or(self.model.as_ref()),
                "reasoning_effort": settings.effort.as_ref().or(self.effort.as_ref()),
                "developer_instructions": null,
            },
        })
    }

    /// Leaves plan mode, everything else staying.
    pub(super) fn leave_plan(&self, thread: &str) -> Value {
        json!({
            "threadId": thread,
            "collaborationMode": self.collaboration(false, &Settings::default()),
        })
    }

    /// Once the lists have come.
    pub(super) fn offer(&self, abilities: ChatAbilities) -> Option<ChatOffer> {
        let (models, skills) = (self.models.as_ref()?, self.skills.as_ref()?);
        let mut modes: Vec<ChatChoice> = PRESETS
            .iter()
            .map(|preset| ChatChoice {
                id: preset.id.to_owned(),
                label: preset.label.to_owned(),
                description: Some(preset.description.to_owned()),
            })
            .collect();
        modes.push(ChatChoice {
            id: PLAN.to_owned(),
            label: "Plan".to_owned(),
            description: Some("Plan first, and change nothing until the plan is approved".into()),
        });
        if self.own.preset().is_none() {
            modes.push(self.own.custom());
        }
        let mut models: Vec<ChatModel> = models
            .iter()
            .filter(|model| !model.hidden || Some(&model.model) == self.model.as_ref())
            .map(offered)
            .collect();
        // One of the user's own provider, which is on no list.
        if let Some(model) = &self.model
            && models.iter().all(|listed| listed.id != *model)
        {
            models.push(offered(&Model {
                model: model.clone(),
                ..Model::default()
            }));
        }
        Some(ChatOffer {
            abilities,
            modes,
            models,
            commands: COMMANDS
                .into_iter()
                .map(|(name, description, hint)| ChatCommand {
                    name: name.to_owned(),
                    description: Some(description.to_owned()),
                    hint: hint.map(str::to_owned),
                })
                .chain(skills.iter().filter(|skill| skill.enabled).map(|skill| {
                    let short = skill
                        .interface
                        .as_ref()
                        .and_then(|interface| interface.short_description.clone());
                    ChatCommand {
                        name: skill.name.clone(),
                        description: short.or_else(|| skill.description.clone()),
                        hint: None,
                    }
                }))
                .collect(),
        })
    }

    /// The Skill a message calls by `/name`.
    pub(super) fn skill(&self, name: &str) -> Option<&Skill> {
        self.skills
            .iter()
            .flatten()
            .find(|skill| skill.enabled && skill.name == name)
    }
}

/// The two of the terminal's commands that Codex takes as requests, in its words.
const COMMANDS: [(&str, &str, Option<&str>); 2] = [
    (
        "compact",
        "Summarize the conversation to prevent hitting the context limit",
        None,
    ),
    (
        "review",
        "Review my current changes and find issues",
        Some("[instructions]"),
    ),
];

fn offered(model: &Model) -> ChatModel {
    ChatModel {
        id: model.model.clone(),
        label: if model.display_name.is_empty() {
            model.model.clone()
        } else {
            model.display_name.clone()
        },
        description: model.description.clone(),
        efforts: model
            .supported_reasoning_efforts
            .iter()
            .map(|effort| ChatChoice {
                id: effort.reasoning_effort.clone(),
                label: effort_label(&effort.reasoning_effort),
                description: effort.description.clone(),
            })
            .collect(),
        speeds: model
            .service_tiers
            .iter()
            .map(|tier| ChatChoice {
                id: speed(&tier.id).to_owned(),
                label: tier.name.clone(),
                description: tier.description.clone(),
            })
            .collect(),
        // One that does not say takes both, as Codex has it.
        takes_images: model
            .input_modalities
            .as_ref()
            .is_none_or(|takes| takes.iter().any(|kind| kind == "image")),
    }
}

fn effort_label(effort: &str) -> String {
    let mut chars = effort.chars();
    match (effort, chars.next()) {
        ("xhigh", _) => "Extra high".to_owned(),
        (_, Some(first)) => first.to_uppercase().chain(chars).collect(),
        _ => String::new(),
    }
}
