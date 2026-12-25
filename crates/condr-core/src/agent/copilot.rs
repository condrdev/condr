//! GitHub Copilot CLI.

use super::hook::HookInput;
use super::hooks::{HookEntry, HookFormat, HookSpec, HookTarget, entry};
use super::skill::SkillsFolder;
use super::{AgentEventKind, AgentSpec, AgentSupport, ChatInterface, InitialPrompt};

pub(super) const SPEC: AgentSpec = AgentSpec {
    id: "copilot",
    label: "GitHub Copilot",
    mark: "copilot.svg",
    brand_color: None,
    executable: "copilot",
    aliases: &["github-copilot"],
    packages: &["@github/copilot"],
    resume: &["--resume={id}"],
    // sessionStart waits for the first prompt, but from 1.0.107 Copilot reports Idle over
    // OSC 7501 once its prompt is ready, and a prompt typed sooner is lost.
    reports_at_startup: true,
    reads_kitty_keys: false,
    program_status: true,
    initial_prompt: InitialPrompt::Flag("-i"),
    start_flag: None,
    chat: ChatInterface::None("its ACP is not verified yet"),
    support: AgentSupport::Full(HookSpec {
        format: HookFormat::FlatList {
            events: HOOKS,
            exec: true,
        },
        dir: |target: &HookTarget| target.env_dir("COPILOT_HOME", ".copilot"),
        file: "hooks/condr.json",
        question_tool: None,
        adjust: Some(adjust),
        prompt_ids: false,
        reply: None,
        enable: None,
        note: Some(
            "Requires Copilot 1.0.107 or newer, which reports its state from startup; older releases can omit the completion hook after an API error, leaving the status Working",
        ),
    }),
    install_url: "https://docs.github.com/en/copilot/how-tos/copilot-cli/set-up-copilot-cli/install-copilot-cli",
    skills: SkillsFolder::Shared,
};

const HOOKS: &[HookEntry] = &[
    entry("sessionStart", AgentEventKind::SessionStart),
    entry("userPromptSubmitted", AgentEventKind::PromptSubmit),
    entry("preToolUse", AgentEventKind::ToolStart),
    entry("postToolUse", AgentEventKind::ToolComplete),
    entry("postToolUseFailure", AgentEventKind::ToolComplete),
    HookEntry {
        matcher: Some("permission_prompt|elicitation_dialog"),
        ..entry("notification", AgentEventKind::PermissionRequest)
    },
    entry("agentStop", AgentEventKind::Stop),
];

/// Copilot may report sessionStart after its first prompt was submitted.
fn adjust(input: &HookInput, event: AgentEventKind) -> Option<AgentEventKind> {
    Some(
        if event == AgentEventKind::SessionStart && input.initial_prompt {
            AgentEventKind::PromptSubmit
        } else {
            event
        },
    )
}
