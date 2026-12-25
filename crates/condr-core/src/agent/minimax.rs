//! MiniMax Code, recognized only (ADR 0035, ADR 0071).

use super::skill::SkillsFolder;
use super::{AgentSpec, AgentSupport, ChatInterface, InitialPrompt};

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
    chat: ChatInterface::None("its ACP is not verified yet"),
    support: AgentSupport::RecognitionOnly(
        "MiniMax Code loads hooks only from plugins its own plugin system has installed, which Condr cannot add to: its state shows only as MiniMax Code reports it to the terminal, and its conversations do not resume",
    ),
    install_url: "https://github.com/MiniMax-AI/minimax-code",
    skills: SkillsFolder::Shared,
};
