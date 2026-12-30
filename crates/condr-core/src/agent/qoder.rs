//! Qoder CLI. Its edition for mainland China is `qodercn.rs`.

use std::path::PathBuf;

use super::hook::HookInput;
use super::hooks::{HookEntry, HookFormat, HookShell, HookSpec, HookTarget, entry};
use super::skill::SkillsFolder;
use super::{AgentEventKind, AgentSpec, AgentSupport, ChatInterface, InitialPrompt};

pub(super) const SPEC: AgentSpec = AgentSpec {
    id: "qoder",
    label: "Qoder CLI",
    mark: "qoder.svg",
    brand_color: None,
    // `qoder`, installed beside it, opens the IDE when its first argument is a path.
    executable: "qodercli",
    aliases: &[],
    packages: &["@qoder-ai/qodercli"],
    resume: &["--resume", "{id}"],
    reports_at_startup: true,
    reads_kitty_keys: false,
    program_status: true,
    // A positional prompt runs once and exits.
    initial_prompt: InitialPrompt::Flag("-i"),
    start_flag: None,
    chat: ChatInterface::None("its ACP is not verified yet"),
    support: AgentSupport::Full(hooks(|target| target.env_dir("QODER_CONFIG_DIR", ".qoder"))),
    install_url: "https://docs.qoder.com/cli/installation",
    skills: SkillsFolder::Shared,
};

/// Both editions' hooks, in the `settings.json` under `dir`.
pub(super) const fn hooks(dir: fn(&HookTarget) -> PathBuf) -> HookSpec {
    HookSpec {
        format: HookFormat::NestedMap {
            events: HOOKS,
            // Git Bash runs the hooks on Windows.
            shell: HookShell::Plain,
            opt_in: false,
        },
        dir,
        file: "settings.json",
        question_tool: Some("AskUserQuestion"),
        adjust: Some(adjust),
        prompt_ids: false,
        reply: None,
        enable: None,
        note: None,
    }
}

/// `Stop` is the main agent's alone, a subagent ends with `SubagentStop`, and
/// `Notification` is narrowed to the kinds that wait on the user.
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

/// An event that fires inside a subagent carries its `agent_id`; it is not the Pane's.
fn adjust(input: &HookInput, event: AgentEventKind) -> Option<AgentEventKind> {
    (!input.in_subagent).then_some(event)
}
