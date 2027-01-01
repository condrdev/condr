//! Antigravity CLI.

use super::hook::HookInput;
use super::hooks::{HookEntry, HookFormat, HookSpec, HookTarget, entry};
use super::skill::SkillsFolder;
use super::{
    AcpChild, AcpSpec, AgentEventKind, AgentKind, AgentSpec, AgentSupport, ChatInterface,
    ChatProtocol, ChatSpec, InitialPrompt, TrustedFolders,
};

pub(super) const SPEC: AgentSpec = AgentSpec {
    id: "antigravity",
    label: "Antigravity CLI",
    mark: "antigravity.svg",
    brand_color: None,
    executable: "agy",
    aliases: &[],
    packages: &[],
    resume: &["--conversation", "{id}"],
    // Its documented contract has no session start.
    reports_at_startup: false,
    reads_kitty_keys: false,
    program_status: true,
    initial_prompt: InitialPrompt::Flag("-i"),
    start_flag: None,
    chat: ChatInterface::Protocol(ChatSpec {
        protocol: ChatProtocol::Acp(&ACP),
        args: &["acp"],
        oldest: [1, 6, 4],
        hands_over: true,
    }),
    support: AgentSupport::Full(HookSpec {
        format: HookFormat::Plugin { events: HOOKS },
        dir: |target: &HookTarget| target.home.join(".gemini/antigravity-cli"),
        file: "plugins/condr/hooks.json",
        question_tool: Some("ask_question"),
        adjust: Some(adjust),
        prompt_ids: false,
        // Antigravity expects a JSON response even from a passive hook. The empty
        // object changes no permissions.
        reply: Some("{}"),
        enable: None,
        note: Some(
            "Enable the condr plugin in Antigravity CLI; hooks expose no permission-wait event, and startup stays Unknown until the first invocation",
        ),
    }),
    install_url: "https://antigravity.google/docs/install?tab=cli",
    skills: SkillsFolder::Shared,
};

const ACP: AcpSpec = AcpSpec {
    agent: AgentKind::Antigravity,
    subagent: "invoke_subagent",
    subagent_title: "/rawInput/Role",
    tool_name: None,
    writes_input: false,
    command: "/rawInput/CommandLine",
    exit_code: "/rawOutput/exit_code",
    output: &[],
    patch: None,
    gone: Some("Session not found"),
    child: Some(AcpChild::CallId),
    own_words: Some("_other"),
    synthetic: None,
    message: None,
    summary: None,
    repeated: None,
    from_cli: None,
    untitled: None,
    failure: Some("⚠ agent executor error: "),
    cuts_commands: true,
    repeats_calls: false,
    request_ids: None,
    tokens: None,
    trusted_folders: Some(TrustedFolders {
        file: ".gemini/antigravity-cli/settings.json",
        list: &["trustedWorkspaces"],
        below: false,
    }),
    ended: None,
    keeps_folder: false,
    terminal_flags: [Some("--mode"), Some("--model"), Some("--effort")],
    model_ends: None,
    refused: &[],
    suggests: None,
    extensions: None,
};

const HOOKS: &[HookEntry] = &[
    entry("PreInvocation", AgentEventKind::PromptSubmit),
    HookEntry {
        matcher: Some("*"),
        ..entry("PreToolUse", AgentEventKind::ToolStart)
    },
    HookEntry {
        matcher: Some("*"),
        ..entry("PostToolUse", AgentEventKind::ToolComplete)
    },
    entry("Stop", AgentEventKind::Stop),
];

/// A Stop ends the turn only once the agent is fully idle.
fn adjust(input: &HookInput, event: AgentEventKind) -> Option<AgentEventKind> {
    (event != AgentEventKind::Stop || input.fully_idle == Some(true)).then_some(event)
}
