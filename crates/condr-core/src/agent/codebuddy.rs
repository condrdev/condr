//! Tencent CodeBuddy Code.

use super::hooks::{HookEntry, HookFormat, HookShell, HookSpec, HookTarget, entry};
use super::skill::SkillsFolder;
use super::{AgentEventKind, AgentSpec, AgentSupport, ChatInterface, InitialPrompt};

pub(super) const SPEC: AgentSpec = AgentSpec {
    id: "codebuddy",
    label: "CodeBuddy Code",
    mark: "codebuddy.svg",
    brand_color: None,
    executable: "codebuddy",
    aliases: &["cbc", "codebuddy-code"],
    packages: &["@tencent-ai/codebuddy-code"],
    resume: &["--resume", "{id}"],
    reports_at_startup: true,
    reads_kitty_keys: false,
    program_status: false,
    initial_prompt: InitialPrompt::Positional,
    start_flag: None,
    chat: ChatInterface::None("its ACP is not verified yet"),
    support: AgentSupport::Full(HookSpec {
        format: HookFormat::NestedMap {
            events: HOOKS,
            shell: HookShell::Plain,
        },
        dir: |target: &HookTarget| target.env_dir("CODEBUDDY_CONFIG_DIR", ".codebuddy"),
        file: "settings.json",
        question_tool: None,
        adjust: None,
        prompt_ids: false,
        reply: None,
        enable: None,
        note: None,
    }),
    install_url: "https://www.codebuddy.ai/docs/cli/installation",
    skills: SkillsFolder::Own(|target: &HookTarget| target.home.join(".codebuddy").join("skills")),
};

/// Claude Code's events: `Stop` is the main agent's alone, a subagent ends with
/// `SubagentStop`, and `Notification` is narrowed to the kinds that wait on the user.
const HOOKS: &[HookEntry] = &[
    entry("SessionStart", AgentEventKind::SessionStart),
    entry("UserPromptSubmit", AgentEventKind::PromptSubmit),
    entry("PermissionRequest", AgentEventKind::PermissionRequest),
    HookEntry {
        matcher: Some("permission_prompt|elicitation_dialog"),
        ..entry("Notification", AgentEventKind::PermissionRequest)
    },
    entry("PreToolUse", AgentEventKind::ToolStart),
    entry("PostToolUse", AgentEventKind::ToolComplete),
    entry("PostToolUseFailure", AgentEventKind::ToolComplete),
    entry("Stop", AgentEventKind::Stop),
    entry("StopFailure", AgentEventKind::StopFailure),
];
