//! MiMo Code, a fork of OpenCode that takes the same TUI plugin.

use super::hooks::{HookFormat, HookSpec, HookTarget};
use super::skill::SkillsFolder;
use super::{AgentSpec, AgentSupport, ChatInterface, InitialPrompt};

pub(super) const SPEC: AgentSpec = AgentSpec {
    id: "mimo",
    label: "MiMo Code",
    mark: "mimo.svg",
    brand_color: None,
    executable: "mimo",
    aliases: &["mimocode"],
    packages: &["@mimo-ai/cli"],
    resume: &["--session", "{id}"],
    reports_at_startup: true,
    reads_kitty_keys: false,
    program_status: false,
    initial_prompt: InitialPrompt::Flag("--prompt"),
    start_flag: None,
    chat: ChatInterface::None("its ACP is not verified yet"),
    support: AgentSupport::Full(HookSpec {
        // A subagent works in the main agent's session, whose status is the main agent's
        // alone.
        format: HookFormat::Script {
            template: include_str!("opencode.js"),
            registry: Some("tui.json"),
        },
        // `$MIMOCODE_HOME/config`, `$XDG_CONFIG_HOME/mimocode` or `~/.config/mimocode`, on
        // every platform.
        dir: |target: &HookTarget| match target.var("MIMOCODE_HOME") {
            Some(home) => home.join("config"),
            None => target
                .env_dir("XDG_CONFIG_HOME", ".config")
                .join("mimocode"),
        },
        file: "condr-tui.js",
        question_tool: None,
        adjust: None,
        prompt_ids: false,
        reply: None,
        enable: None,
        note: None,
    }),
    install_url: "https://mimo.xiaomi.com/mimocode/install",
    skills: SkillsFolder::Shared,
};
