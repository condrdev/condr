//! MiMo Code, a fork of OpenCode that takes the same TUI plugin.

use super::hooks::{HookFormat, HookSpec, HookTarget};
use super::skill::SkillsFolder;
use super::{
    AcpSpec, AgentKind, AgentSpec, AgentSupport, ChatInterface, ChatProtocol, ChatSpec,
    InitialPrompt, TrustedFolders,
};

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
    chat: ChatInterface::Protocol(ChatSpec {
        protocol: ChatProtocol::Acp(&ACP),
        args: &["acp"],
        oldest: [0, 1, 18],
        hands_over: false,
    }),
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

const ACP: AcpSpec = AcpSpec {
    agent: AgentKind::MiMo,
    subagent: "actor",
    subagent_title: "/rawInput/operation/description",
    tool_name: Some("/firstTitle"),
    writes_input: false,
    command: "/rawInput/command",
    exit_code: "/rawOutput/metadata/exit",
    output: &[],
    patch: None,
    // An internal error with nothing to say of it, which others have.
    gone: Some("\"data\":{}"),
    // Nothing tells what one does from what the main Agent does.
    child: None,
    own_words: None,
    synthetic: None,
    message: None,
    summary: None,
    repeated: None,
    from_cli: None,
    untitled: Some("New session - "),
    failure: None,
    cuts_commands: false,
    repeats_calls: true,
    request_ids: None,
    tokens: Some("/usage/totalTokens"),
    // shortcut: `MIMOCODE_HOME` and `XDG_DATA_HOME` move it, and Condr asks once more there;
    // read them once someone who set one minds.
    trusted_folders: Some(TrustedFolders {
        file: ".local/share/mimocode/trusted-workspaces.json",
        list: &["trustedPaths"],
        below: true,
    }),
    ended: None,
    keeps_folder: true,
    // It has `--model` and `--agent`, and with `--session` goes by its record all the same.
    terminal_flags: [None; 3],
    model_ends: None,
    // After an edit that was allowed it wants the Client to write it as well, and does it itself.
    refused: &["fs/write_text_file"],
    suggests: None,
    extensions: None,
};
