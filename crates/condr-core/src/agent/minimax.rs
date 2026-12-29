//! MiniMax Code, recognized only in a terminal (ADR 0035, ADR 0071).

use super::skill::SkillsFolder;
use super::{
    AcpSpec, AgentKind, AgentSpec, AgentSupport, ChatInterface, ChatProtocol, ChatSpec,
    InitialPrompt,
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
    support: AgentSupport::RecognitionOnly(
        "MiniMax Code loads hooks only from plugins its own plugin system has installed, which Condr cannot add to: its state shows only as MiniMax Code reports it to the terminal, and its conversations do not resume",
    ),
    install_url: "https://github.com/MiniMax-AI/minimax-code",
    skills: SkillsFolder::Shared,
};

const ACP: AcpSpec = AcpSpec {
    agent: AgentKind::MiniMax,
    subagent: "task",
    subagent_title: "/rawInput/description",
    tool_name: None,
    writes_input: false,
    command: "/rawInput/command",
    exit_code: "/rawOutput/details/execution/exitCode",
    // A subagent's, whose text has much else around it.
    output: Some("/rawOutput/details/final_text"),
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
    extensions: None,
};
