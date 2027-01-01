//! Kimi Code, fully supported through its own reports (ADR 0071).

use super::hooks::{HookEntry, HookFormat, HookSpec, HookTarget, TomlKeys, entry};
use super::skill::SkillsFolder;
use super::{
    AcpSpec, AgentEventKind, AgentKind, AgentSpec, AgentSupport, ChatInterface, ChatProtocol,
    ChatSpec, InitialPrompt,
};

pub(super) const SPEC: AgentSpec = AgentSpec {
    id: "kimi",
    label: "Kimi Code",
    mark: "kimi.svg",
    brand_color: None,
    executable: "kimi",
    aliases: &["kimi-code"],
    packages: &[],
    resume: &["--session", "{id}"],
    // It reports over OSC 7501 once its prompt shows, before any session exists.
    reports_at_startup: true,
    reads_kitty_keys: false,
    program_status: true,
    // `-p` runs one prompt without the TUI.
    initial_prompt: InitialPrompt::None,
    start_flag: None,
    chat: ChatInterface::Protocol(ChatSpec {
        protocol: ChatProtocol::Acp(&ACP),
        args: &["acp"],
        oldest: [2, 11, 1],
        hands_over: false,
    }),
    // A subagent's Stop arrives under the main session's ID, so the hooks only name the
    // conversation; the state is what Kimi Code reports itself.
    support: AgentSupport::ProgramStatus(HookSpec {
        format: HookFormat::TomlArray {
            events: HOOKS,
            keys: TomlKeys {
                event: "event",
                matcher: "matcher",
                named: false,
            },
        },
        dir: |target: &HookTarget| target.env_dir("KIMI_CODE_HOME", ".kimi-code"),
        file: "config.toml",
        question_tool: None,
        adjust: None,
        prompt_ids: false,
        reply: None,
        enable: None,
        note: Some(
            "Requires Kimi Code 2.4 or newer, which reports its own state; its hooks only name the conversation, and a subagent's Stop shares the main session's ID",
        ),
    }),
    install_url: "https://moonshotai.github.io/kimi-cli/en/guides/getting-started.html",
    skills: SkillsFolder::Shared,
};

const ACP: AcpSpec = AcpSpec {
    agent: AgentKind::Kimi,
    subagent: "Agent",
    subagent_title: "/rawInput/description",
    tool_name: Some("/firstTitle"),
    writes_input: true,
    command: "/rawInput/command",
    exit_code: "/rawOutput/exitCode",
    output: &[],
    patch: None,
    gone: Some("Unknown sessionId"),
    child: None,
    own_words: Some("_other"),
    synthetic: None,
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
    keeps_folder: true,
    terminal_flags: [None, Some("--model"), None],
    model_ends: None,
    refused: &[],
    suggests: None,
    extensions: None,
};

/// A session starts with its first message or a resume; a subagent starts none.
const HOOKS: &[HookEntry] = &[entry("SessionStart", AgentEventKind::SessionStart)];
