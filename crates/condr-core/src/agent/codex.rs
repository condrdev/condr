//! Codex.

use super::hooks::{HookEntry, HookFormat, HookShell, HookSpec, HookTarget, entry};
use super::skill::SkillsFolder;
use super::{
    AgentEventKind, AgentKind, AgentSpec, AgentSupport, ChatInterface, ChatProtocol, ChatSpec,
    InitialPrompt, StartFlag,
};

pub(super) const SPEC: AgentSpec = AgentSpec {
    id: "codex",
    label: "Codex",
    mark: "codex.svg",
    brand_color: None,
    executable: "codex",
    aliases: &[],
    packages: &["@openai/codex"],
    resume: &["resume", "{id}"],
    // SessionStart waits for the first prompt.
    reports_at_startup: false,
    reads_kitty_keys: false,
    program_status: true,
    initial_prompt: InitialPrompt::Positional,
    // Its shared background server would keep the conversation for a minute after the
    // terminal has gone, so a Chat could not take it over (ADR 0115).
    start_flag: Some(StartFlag {
        flag: "--no-daemon",
        since: [0, 165, 0],
    }),
    chat: ChatInterface::Protocol(ChatSpec {
        protocol: ChatProtocol::AppServer,
        args: &["app-server"],
        // The first with `--no-daemon`, without which a terminal keeps the conversation.
        oldest: [0, 165, 0],
        hands_over: true,
    }),
    support: AgentSupport::Full(HookSpec {
        format: HookFormat::NestedMap {
            events: HOOKS,
            shell: HookShell::PowerShell,
            opt_in: false,
        },
        dir: |target: &HookTarget| target.env_dir("CODEX_HOME", ".codex"),
        file: "hooks.json",
        question_tool: None,
        adjust: None,
        prompt_ids: false,
        reply: None,
        enable: Some(enable_hooks),
        note: Some(
            "Codex runs hooks only with the hooks feature enabled and, unless managed, after they are trusted from /hooks inside Codex",
        ),
    }),
    install_url: "https://github.com/openai/codex",
    skills: SkillsFolder::Shared,
};

/// Whether `command` is the server all of the user's Codex terminals share, or what keeps
/// that up to date: the first terminal started it, and it goes on for the others (ADR 0115).
#[cfg(feature = "runtime")]
pub(super) fn runs_shared_server(command: &[std::ffi::OsString]) -> bool {
    let has = |wanted: &str| command.iter().any(|arg| arg == wanted);
    let program = command.first().map(std::path::Path::new);
    program
        .and_then(|program| program.file_stem())
        .is_some_and(|name| name == SPEC.executable)
        && has("app-server")
        && (has("--listen") || has("daemon"))
}

const HOOKS: &[HookEntry] = &[
    entry("SessionStart", AgentEventKind::SessionStart),
    entry("UserPromptSubmit", AgentEventKind::PromptSubmit),
    entry("PermissionRequest", AgentEventKind::PermissionRequest),
    entry("PreToolUse", AgentEventKind::ToolStart),
    entry("PostToolUse", AgentEventKind::ToolComplete),
    entry("Stop", AgentEventKind::Stop),
    // Codex clamps Interrupt hooks to 3 s and warns in the TUI about anything longer.
    HookEntry {
        timeout_secs: 3,
        ..entry("Interrupt", AgentEventKind::Interrupt)
    },
];

/// Codex ignores hooks.json until its hooks feature is on; the user can also set
/// `[features] hooks = true` in config.toml by hand, which the error text says.
fn enable_hooks() -> Result<(), String> {
    // Discovery also finds `codex.cmd`, which a bare `Command::new("codex")` cannot on
    // Windows.
    let codex = crate::agent::discovery::discover()
        .into_iter()
        .find(|found| found.kind == AgentKind::Codex)
        .map_or_else(|| SPEC.executable.into(), |found| found.executable);
    let hint = "set [features] hooks = true in Codex's config.toml";
    match std::process::Command::new(codex)
        .args(["features", "enable", "hooks"])
        .stdin(std::process::Stdio::null())
        .output()
    {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => Err(format!(
            "codex features enable hooks failed ({}): {}; {hint}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )),
        Err(error) => Err(format!(
            "could not run codex to enable hooks: {error}; {hint}"
        )),
    }
}

#[cfg(all(test, feature = "runtime"))]
mod tests {
    use super::runs_shared_server;

    #[test]
    fn the_shared_server_is_told_from_a_chats_and_a_terminal() {
        let runs = |line: &str| {
            let command: Vec<_> = line.split(' ').map(Into::into).collect();
            runs_shared_server(&command)
        };
        assert!(runs(
            "/opt/codex app-server --listen unix:///tmp/codex.sock"
        ));
        assert!(runs("codex app-server daemon run"));
        assert!(!runs("codex app-server"), "a Chat's own");
        assert!(!runs("codex resume --no-daemon abc"));
        assert!(!runs("node app-server --listen 80"));
        assert!(!runs_shared_server(&[]));
    }
}
