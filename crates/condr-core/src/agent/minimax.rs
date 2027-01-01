//! MiniMax Code, fully supported through its own reports (ADR 0071).

use super::hooks::{HookEntry, HookFormat, HookShell, HookSpec, HookTarget, entry};
use super::skill::SkillsFolder;
use super::{
    AcpSpec, AgentEventKind, AgentKind, AgentSpec, AgentSupport, ChatInterface, ChatProtocol,
    ChatSpec, InitialPrompt,
};

pub(super) const SPEC: AgentSpec = AgentSpec {
    id: "minimax",
    label: "MiniMax Code",
    mark: "minimax.svg",
    // MiniMax's pink, as the published mark carries it.
    brand_color: Some(0xE73562),
    executable: "mcode",
    aliases: &["minimax-code"],
    packages: &["@minimax-ai/code"],
    resume: &["--session", "{id}"],
    // It reports over OSC 7501 (`app=mcode`) once its prompt shows.
    reports_at_startup: true,
    reads_kitty_keys: false,
    program_status: true,
    initial_prompt: InitialPrompt::Positional,
    start_flag: None,
    chat: ChatInterface::Protocol(ChatSpec {
        protocol: ChatProtocol::Acp(&ACP),
        args: &["acp"],
        oldest: [0, 9, 3],
        hands_over: false,
    }),
    // Its hooks say nothing of a Turn interrupted or failed, and end one that waits for an
    // answer, so they only name the conversation; the state is what it reports itself.
    support: AgentSupport::ProgramStatus(HookSpec {
        format: HookFormat::NestedMap {
            events: HOOKS,
            // cmd, which runs a quoted path as it is.
            shell: HookShell::Plain,
            opt_in: true,
        },
        dir: |target: &HookTarget| target.env_dir("MINIMAX_DATA_DIR", ".minimax"),
        file: "hooks.json",
        question_tool: None,
        adjust: None,
        prompt_ids: false,
        reply: None,
        enable: None,
        note: Some(
            "Requires MiniMax Code 0.7.8 or newer, which reports its own state; its hook only names the conversation, and installing it switches on its hooks file, where hooks that were off stay off",
        ),
    }),
    install_url: "https://github.com/MiniMax-AI/minimax-code",
    skills: SkillsFolder::Shared,
};

/// Not `SessionStart`: a side chat (`/btw`) starts a session of its own, and nothing starts
/// again on the way back. A subagent fires neither.
const HOOKS: &[HookEntry] = &[entry("UserPromptSubmit", AgentEventKind::PromptSubmit)];

const ACP: AcpSpec = AcpSpec {
    agent: AgentKind::MiniMax,
    subagent: "task",
    subagent_title: "/rawInput/description",
    tool_name: None,
    writes_input: false,
    command: "/rawInput/command",
    exit_code: "/rawOutput/details/execution/exitCode",
    // A subagent's, whose text has much else around it.
    output: &["/rawOutput/details/final_text"],
    patch: Some("/rawOutput/details/patch"),
    gone: Some("Resource not found"),
    // Nothing tells what one does, only what it came to.
    child: None,
    own_words: Some("__other"),
    synthetic: None,
    message: None,
    summary: None,
    repeated: None,
    from_cli: Some("<questionnaire-response>"),
    untitled: None,
    failure: None,
    cuts_commands: false,
    repeats_calls: false,
    request_ids: Some("perm_"),
    tokens: None,
    // It runs nothing of a folder's own before a person has approved that.
    trusted_folders: None,
    ended: None,
    keeps_folder: false,
    terminal_flags: [None; 3],
    model_ends: None,
    refused: &[],
    suggests: None,
    extensions: None,
};
