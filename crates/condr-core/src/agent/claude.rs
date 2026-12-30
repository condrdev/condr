//! Claude Code.

use std::path::PathBuf;

use super::hooks::{HookEntry, HookFormat, HookShell, HookSpec, HookTarget, entry};
use super::skill::SkillsFolder;
use super::{
    AgentEventKind, AgentSpec, AgentSupport, ChatInterface, ChatProtocol, ChatSpec, InitialPrompt,
};

pub(super) const SPEC: AgentSpec = AgentSpec {
    id: "claude",
    label: "Claude",
    mark: "claude.svg",
    // Anthropic's terracotta, as the published mark carries it.
    brand_color: Some(0xD97757),
    executable: "claude",
    aliases: &["claude-code"],
    packages: &["@anthropic-ai/claude-code"],
    resume: &["--resume", "{id}"],
    reports_at_startup: true,
    reads_kitty_keys: true,
    program_status: true,
    initial_prompt: InitialPrompt::Positional,
    start_flag: None,
    chat: ChatInterface::Protocol(ChatSpec {
        protocol: ChatProtocol::StreamJson,
        // No `-p`, as Anthropic's SDKs pass none: it is to imply `--bare`, which drops
        // hooks, MCP, skills and the sign-in.
        args: &[
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--permission-prompt-tool",
            "stdio",
            "--thinking-display",
            "summarized",
        ],
        // From which a background subagent's permission requests arrive.
        oldest: [2, 1, 296],
        hands_over: true,
    }),
    support: AgentSupport::Full(HookSpec {
        format: HookFormat::NestedMap {
            events: HOOKS,
            // Git Bash runs the hooks on Windows.
            shell: HookShell::Plain,
            opt_in: false,
        },
        dir: config_dir,
        file: "settings.json",
        question_tool: Some("AskUserQuestion"),
        adjust: None,
        prompt_ids: false,
        reply: None,
        enable: None,
        note: None,
    }),
    install_url: "https://code.claude.com/docs/en/setup",
    skills: SkillsFolder::Own(|target: &HookTarget| config_dir(target).join("skills")),
};

/// Where its hooks and skills live: `$CLAUDE_CONFIG_DIR`, else `~/.claude`.
fn config_dir(target: &HookTarget) -> PathBuf {
    target.env_dir("CLAUDE_CONFIG_DIR", ".claude")
}

/// `Notification` is narrowed to the kinds that wait on the user; a user interrupt fires
/// nothing, which ADR 0014 accepts.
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
    entry("Stop", AgentEventKind::Stop),
    entry("StopFailure", AgentEventKind::StopFailure),
];
