//! OpenCode.

use super::hooks::{HookFormat, HookSpec, HookTarget};
use super::skill::SkillsFolder;
use super::{
    AcpChild, AcpSpec, AgentKind, AgentSpec, AgentSupport, ChatInterface, ChatProtocol, ChatSpec,
    InitialPrompt,
};

pub(super) const SPEC: AgentSpec = AgentSpec {
    id: "opencode",
    label: "OpenCode",
    mark: "opencode.svg",
    brand_color: None,
    executable: "opencode",
    aliases: &[],
    packages: &["opencode-ai"],
    resume: &["--session", "{id}"],
    reports_at_startup: true,
    reads_kitty_keys: false,
    // OpenCode 2 does, from 2.2; the 1.x line does not.
    program_status: true,
    initial_prompt: InitialPrompt::Flag("--prompt"),
    start_flag: None,
    chat: ChatInterface::Protocol(ChatSpec {
        protocol: ChatProtocol::Acp(&ACP),
        args: &["acp"],
        oldest: [2, 6, 7],
        hands_over: false,
    }),
    support: AgentSupport::Full(HookSpec {
        // OpenCode's TUI owns the selected conversation; backend events may belong to
        // other roots or subagents. The plugin reads the current route and its native
        // status.
        format: HookFormat::Script {
            template: include_str!("opencode.js"),
            registry: Some("tui.json"),
        },
        // `$XDG_CONFIG_HOME/opencode` or `~/.config/opencode`, on every platform.
        dir: |target: &HookTarget| {
            target
                .var("XDG_CONFIG_HOME")
                .unwrap_or_else(|| target.home.join(".config"))
                .join("opencode")
        },
        file: "condr-tui.js",
        question_tool: None,
        adjust: None,
        prompt_ids: false,
        reply: None,
        enable: None,
        note: None,
    }),
    install_url: "https://opencode.ai/docs",
    skills: SkillsFolder::Shared,
};

/// Of 2.x: 1.x never sends a subagent's permission request, and its Turn waits for good.
const ACP: AcpSpec = AcpSpec {
    agent: AgentKind::OpenCode,
    subagent: "subagent",
    subagent_title: "/rawInput/description",
    tool_name: None,
    writes_input: false,
    command: "/rawInput/command",
    exit_code: "/rawOutput/metadata/exit",
    output: &[],
    patch: None,
    gone: Some("session not found"),
    child: Some(AcpChild::Noted("/_meta/opencode~1child-session")),
    own_words: Some("_custom"),
    synthetic: None,
    message: None,
    summary: None,
    repeated: None,
    from_cli: None,
    untitled: Some("New session - "),
    failure: None,
    cuts_commands: false,
    repeats_calls: false,
    request_ids: None,
    tokens: None,
    trusted_folders: None,
    ended: None,
    keeps_folder: false,
    terminal_flags: [None; 3],
    model_ends: None,
    refused: &[],
    suggests: None,
    extensions: None,
};
