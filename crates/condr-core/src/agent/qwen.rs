//! Qwen Code.

use super::hook::HookInput;
use super::hooks::{HookEntry, HookFormat, HookShell, HookSpec, HookTarget, entry};
use super::skill::SkillsFolder;
use super::{
    AcpChild, AcpSpec, AcpSuggests, AgentEventKind, AgentKind, AgentSpec, AgentSupport,
    ChatInterface, ChatProtocol, ChatSpec, InitialPrompt,
};

pub(super) const SPEC: AgentSpec = AgentSpec {
    id: "qwen",
    label: "Qwen Code",
    mark: "qwen.svg",
    brand_color: None,
    executable: "qwen",
    // The `app` its OSC 7501 reports carry.
    aliases: &["qwen-code"],
    packages: &["@qwen-code/qwen-code"],
    resume: &["--resume", "{id}"],
    reports_at_startup: true,
    reads_kitty_keys: false,
    program_status: true,
    initial_prompt: InitialPrompt::Flag("-i"),
    start_flag: None,
    chat: ChatInterface::Protocol(ChatSpec {
        protocol: ChatProtocol::Acp(&ACP),
        args: &["--acp"],
        oldest: [0, 34, 0],
        hands_over: false,
    }),
    support: AgentSupport::Full(HookSpec {
        format: HookFormat::NestedMap {
            events: HOOKS,
            shell: HookShell::Plain,
            opt_in: false,
        },
        dir: |target: &HookTarget| target.env_dir("QWEN_HOME", ".qwen"),
        file: "settings.json",
        question_tool: None,
        adjust: Some(adjust),
        prompt_ids: false,
        reply: None,
        enable: None,
        note: None,
    }),
    install_url: "https://github.com/QwenLM/qwen-code",
    skills: SkillsFolder::Shared,
};

const ACP: AcpSpec = AcpSpec {
    agent: AgentKind::Qwen,
    subagent: "agent",
    subagent_title: "/rawInput/description",
    tool_name: Some("/_meta/toolName"),
    writes_input: false,
    command: "/rawInput/command",
    exit_code: "/rawOutput/exitCode",
    output: &[],
    patch: None,
    gone: Some("Resource not found: session"),
    child: Some(AcpChild::Call("/_meta/parentToolCallId")),
    own_words: None,
    synthetic: Some("/_meta/qwenDiscreteMessage"),
    message: Some("/_meta/qwenTranscript/sourceRecordIds"),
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
    terminal_flags: [Some("--approval-mode"), Some("--model"), None],
    model_ends: Some("("),
    // Whether there are more messages for the Turn, and that one begins by itself.
    refused: &["craft/drainMidTurnQueue", "_qwencode/start_turn"],
    suggests: Some(AcpSuggests::Tells("qwen/notify/session/prompt-suggestion")),
    extensions: None,
};

/// `Stop` is the main agent's alone; a subagent ends with `SubagentStop`.
const HOOKS: &[HookEntry] = &[
    entry("SessionStart", AgentEventKind::SessionStart),
    entry("UserPromptSubmit", AgentEventKind::PromptSubmit),
    entry("PermissionRequest", AgentEventKind::PermissionRequest),
    HookEntry {
        matcher: Some("permission_prompt"),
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
