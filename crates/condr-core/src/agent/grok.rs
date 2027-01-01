//! Grok Build.

use super::hooks::{HookEntry, HookFormat, HookShell, HookSpec, HookTarget, entry};
use super::skill::SkillsFolder;
use super::{
    AcpExtensions, AcpSpec, AcpSuggests, AgentEventKind, AgentKind, AgentSpec, AgentSupport,
    ChatInterface, ChatProtocol, ChatSpec, InitialPrompt,
};

pub(super) const SPEC: AgentSpec = AgentSpec {
    id: "grok",
    label: "Grok Build",
    mark: "grok.svg",
    brand_color: None,
    executable: "grok",
    aliases: &["grok-build"],
    packages: &[],
    resume: &["--resume", "{id}"],
    reports_at_startup: true,
    reads_kitty_keys: false,
    program_status: true,
    initial_prompt: InitialPrompt::Positional,
    start_flag: None,
    chat: ChatInterface::Protocol(ChatSpec {
        protocol: ChatProtocol::Acp(&ACP),
        args: &["--no-auto-update", "agent", "stdio"],
        oldest: [1, 0, 116],
        hands_over: true,
    }),
    support: AgentSupport::Full(HookSpec {
        format: HookFormat::NestedMap {
            events: HOOKS,
            // PowerShell by default on Windows, but users may select Git Bash or cmd.
            shell: HookShell::PowerShellUnless("GROK_SHELL"),
            opt_in: false,
        },
        dir: |target: &HookTarget| target.env_dir("GROK_HOME", ".grok"),
        file: "hooks/condr.json",
        question_tool: None,
        adjust: None,
        prompt_ids: true,
        reply: None,
        enable: None,
        note: Some(
            "Grok Stop hooks can request continuation; completion may appear early when other Stop hooks block. Native idle notifications repair missed completion reports",
        ),
    }),
    install_url: "https://docs.grok.com/build/overview",
    skills: SkillsFolder::Shared,
};

const ACP: AcpSpec = AcpSpec {
    agent: AgentKind::Grok,
    subagent: "spawn_subagent",
    subagent_title: "/rawInput/description",
    tool_name: Some("/_meta/x.ai~1tool/name"),
    writes_input: false,
    command: "/rawInput/command",
    exit_code: "/rawOutput/exit_code",
    output: &[],
    patch: None,
    gone: Some("FS_NOT_FOUND"),
    child: None,
    own_words: None,
    synthetic: Some("/_meta/syntheticPrompt"),
    message: None,
    summary: None,
    repeated: None,
    from_cli: None,
    untitled: None,
    failure: None,
    cuts_commands: false,
    repeats_calls: false,
    request_ids: None,
    tokens: None,
    trusted_folders: None,
    ended: None,
    keeps_folder: false,
    terminal_flags: [None, Some("--model"), Some("--reasoning-effort")],
    model_ends: None,
    refused: &[],
    suggests: Some(AcpSuggests::Answers("_x.ai/suggestPrompt")),
    extensions: Some(&AcpExtensions {
        question: "_x.ai/ask_user_question",
        plan: "_x.ai/exit_plan_mode",
        trust: "_x.ai/folder_trust/request",
        trust_capability: "x.ai/folderTrust",
        notification: "_x.ai/session_notification",
        version: "/_meta/agentVersion",
        diff_line: "/_meta/details/0/old_line",
        time: "/_meta/agentTimestampMs",
        tokens: "/_meta/totalTokens",
        model_tokens: "/_meta/totalContextTokens",
    }),
};

const HOOKS: &[HookEntry] = &[
    entry("SessionStart", AgentEventKind::SessionStart),
    entry("UserPromptSubmit", AgentEventKind::PromptSubmit),
    entry("PreToolUse", AgentEventKind::ToolStart),
    entry("PostToolUse", AgentEventKind::ToolComplete),
    entry("PostToolUseFailure", AgentEventKind::ToolComplete),
    HookEntry {
        matcher: Some("permission_prompt"),
        ..entry("Notification", AgentEventKind::PermissionRequest)
    },
    HookEntry {
        matcher: Some("idle_prompt"),
        ..entry("Notification", AgentEventKind::Stop)
    },
    entry("Stop", AgentEventKind::Stop),
    entry("StopFailure", AgentEventKind::StopFailure),
    entry("StopCancelled", AgentEventKind::Interrupt),
];
