//! Tencent CodeBuddy Code.

use super::hooks::{HookEntry, HookFormat, HookShell, HookSpec, HookTarget, entry};
use super::skill::SkillsFolder;
use super::{
    AcpChild, AcpSpec, AgentEventKind, AgentKind, AgentSpec, AgentSupport, ChatInterface,
    ChatProtocol, ChatSpec, InitialPrompt, TrustedFolders,
};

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
    chat: ChatInterface::Protocol(ChatSpec {
        protocol: ChatProtocol::Acp(&ACP),
        args: &["--acp"],
        oldest: [2, 192, 0],
        hands_over: false,
    }),
    support: AgentSupport::Full(HookSpec {
        format: HookFormat::NestedMap {
            events: HOOKS,
            shell: HookShell::Plain,
            opt_in: false,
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

const ACP: AcpSpec = AcpSpec {
    agent: AgentKind::CodeBuddy,
    subagent: "Agent",
    subagent_title: "/rawInput/description",
    tool_name: Some("/_meta/codebuddy.ai~1toolName"),
    writes_input: false,
    command: "/rawInput/command",
    exit_code: "/_meta/codebuddy.ai~1rawResponse/exitCode",
    output: &["/rawOutput/text"],
    patch: None,
    gone: None,
    child: Some(AcpChild::Call("/_meta/codebuddy.ai~1parentToolCallId")),
    own_words: None,
    synthetic: None,
    message: Some("/messageId"),
    summary: Some("/_meta/codebuddy.ai~1isCompactInternal"),
    repeated: Some("/_meta/codebuddy.ai~1memberEvent"),
    from_cli: Some("<teammate-message "),
    untitled: None,
    failure: None,
    cuts_commands: false,
    repeats_calls: false,
    request_ids: None,
    tokens: None,
    trusted_folders: Some(TrustedFolders {
        file: ".codebuddy/settings.json",
        list: &["trustedDirectories"],
        below: false,
    }),
    ended: Some("session_end"),
    keeps_folder: false,
    terminal_flags: [Some("--permission-mode"), Some("--model"), Some("--effort")],
    model_ends: None,
    refused: &[],
    suggests: None,
    extensions: None,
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
