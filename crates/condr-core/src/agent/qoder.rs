//! Qoder CLI. Its edition for mainland China is `qodercn.rs`.

use std::path::PathBuf;

use super::hook::HookInput;
use super::hooks::{HookEntry, HookFormat, HookShell, HookSpec, HookTarget, entry};
use super::skill::SkillsFolder;
use super::{
    AcpSpec, AgentEventKind, AgentKind, AgentSpec, AgentSupport, ChatInterface, ChatProtocol,
    ChatSpec, InitialPrompt, TrustedFolders,
};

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
    chat: chat(&ACP),
    support: AgentSupport::Full(hooks(|target| target.env_dir("QODER_CONFIG_DIR", ".qoder"))),
    install_url: "https://docs.qoder.com/cli/installation",
    skills: SkillsFolder::Shared,
};

/// Both editions' Chat.
pub(super) const fn chat(acp: &'static AcpSpec) -> ChatInterface {
    ChatInterface::Protocol(ChatSpec {
        protocol: ChatProtocol::Acp(acp),
        args: &["--acp"],
        oldest: [1, 2, 7],
        hands_over: false,
    })
}

/// Read out of its code: signed out it opens no conversation, so nothing of it is recorded.
pub(super) const ACP: AcpSpec = AcpSpec {
    agent: AgentKind::Qoder,
    subagent: "Agent",
    subagent_title: "/rawInput/description",
    tool_name: Some("/_meta/qoder/toolName"),
    writes_input: false,
    command: "/rawInput/command",
    // Only a call told again has it.
    exit_code: "/rawOutput/exitCode",
    // Its content has it in a fence, and told again as the whole record of the call in JSON.
    output: &["/rawOutput", "/rawOutput/stdout", "/rawOutput/file/content"],
    patch: None,
    gone: Some("INVALID_SESSION_IDENTIFIER"),
    // The calls of one come with no mark of it, and its words not at all.
    child: None,
    own_words: None,
    synthetic: None,
    message: None,
    summary: None,
    repeated: None,
    from_cli: None,
    untitled: Some("Empty conversation"),
    failure: None,
    cuts_commands: false,
    repeats_calls: false,
    request_ids: None,
    tokens: None,
    trusted_folders: Some(TrustedFolders {
        file: ".qoder/settings.json",
        list: &["permissions", "trustDirectories"],
        below: true,
    }),
    ended: None,
    keeps_folder: true,
    terminal_flags: [None; 3],
    model_ends: None,
    refused: &[],
    suggests: None,
    extensions: None,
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
