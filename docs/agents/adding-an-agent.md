# Adding an agent CLI

Condr supports only the agent CLIs it ships an integration for (ADR 0035). A CLI that is not supported arrives through an Issue (the "Agent CLI request" template) or a pull request that adds it. Everything Condr knows about one agent lives in one `AgentSpec`.

## Pick the level

The level follows from what the CLI's own hooks can report, never from how far its integration has been tried.

- **Fully supported**: the hooks report a turn starting, and the main agent's turn ending told apart from a subagent's, so `Working` and `Idle` can be trusted. An agent with no event for a permission prompt or a question still qualifies; its `note` says it never shows `Blocked` for that.
- **Fully supported through its own reports** (ADR 0071): the CLI reports its root record over the Program Status Protocol (OSC 7501, ADR 0044), but its hooks cannot tell a subagent's Stop from the main agent's, or miss how a turn ends in releases that all report it themselves. Its `support` is `AgentSupport::ProgramStatus(hooks)`, and `hooks` installs only what names the conversation, a session start or a prompt a subagent does not fire: its events never set the state. Kimi Code is the example; MiniMax Code takes the prompt, since its side chat starts a session of its own.
- **Recognized only**: the process table names it, but its hooks can neither report a state worth trusting nor name its conversation reliably. Its `support` is `AgentSupport::RecognitionOnly(reason)` and nothing is installed; it stays `Unknown` unless it reports through the Program Status Protocol itself. Goose is the example: a subagent starts its own session in its hooks as the main agent does.

An agent's reports count once the `app` they carry resolves to it through `AgentKind::parse_label`, so its `app` value (`claude-code`, `grok-build`) must be its id, its executable or one of its `aliases`; [program-status-emitters.md](../research/program-status-emitters.md) lists what each CLI sends.

Never guess a state from the screen (ADR 0014). If the hooks cannot tell the main agent's Stop from a subagent's, the agent is fully supported through its own reports when it speaks the protocol, and recognized only when it does not.

## What to change

1. **The spec.** Add `crates/condr-core/src/agent/<id>.rs` holding `pub(super) const SPEC: AgentSpec`. Copy the agent closest to the new one's hook format: `claude.rs` for a nested JSON hook map, `antigravity.rs` for a plugin with a manifest, `cursor.rs` or `copilot.rs` for a flat list, `opencode.rs` or `pi.rs` for a script Condr owns. Every field is required. Decide `reports_at_startup` from the CLI's documented events: an agent that sends nothing before its first prompt must say `false`, or `agent start` waits out its timeout. Set `initial_prompt` to how the CLI's interactive mode takes a first prompt it then submits, a positional argument or a flag such as `--prompt` or `-i`, from its documentation; a Task's Start passes one short sentence through it (ADR 0068), and an agent with none cannot be started on a Task. Set `start_flag` only for a flag every start of Condr's own must carry, with the version that brought it, as Codex's `--no-daemon` (ADR 0115). Leave `reads_kitty_keys` `false` unless the CLI was seen to act on a kitty key report it never negotiated: on a Windows Server Condr sends such an agent Cmd+C in kitty form, and anything the agent runs in the foreground receives it too. Set `program_status` when a released version reports over OSC 7501 (ADR 0044), which Settings › Agent integrations marks. Set `install_url` to the CLI's official install page, which First-run setup links when no Agent is found and Settings while this one is not (ADR 0105). Set `skills` from the CLI's documentation of where it reads user skills: `SkillsFolder::Shared` when it reads `~/.agents/skills`, even beside folders of its own, and `SkillsFolder::Own` with the folder only when it does not, as Claude Code and CodeBuddy Code do; the Condr Skill is written there while the agent is on PATH.
2. **The identity.** Add the module to `agent/mod.rs`, a value to `AgentKind`, `AgentKind::ALL` and `spec()`, and an `AGENT_KIND_<ID>` after the last value in `proto/condr/v1/session.proto`. The compiler names each `match` that misses it. An older peer reads the new value as `OTHER` (ADR 0028).
3. **What only this agent needs.** Put it in its module: a field when a value says it (`question_tool`, `prompt_ids`, `reply`), a function when it takes logic (`adjust`, `enable`). A new hook format goes into `agent/hooks.rs` only when no existing one fits.
4. **The mark.** Add `assets/agents/<id>.svg`, recolored to `currentColor`, with its line in `assets/agents/NOTICE`, then add it to `CONDR_ICON_PATHS` and the `load` match in `crates/condr-gui/src/assets.rs`. Run `cargo xtask licenses` so the Settings › Licenses page, `crates/condr-gui/assets/licenses.md`, carries the new NOTICE line.
5. **The Chat.** Set `chat` to `ChatInterface::None` with the reason, which people read. An Agent that speaks a structured protocol gets its Chat afterwards, below.
6. **The snapshot.** Run `CONDR_UPDATE_SNAPSHOTS=1 cargo test -p condr-core --test agent_hooks every_agent_installs_exactly_its_snapshot` and review every file it writes under `crates/condr-core/tests/hook_snapshots/<id>/`. A fully supported agent must write at least one file; a recognized-only agent writes none.
7. **The documentation.** Add the agent to its level on the website's Agents page (`website/src/content/docs/zh-cn/docs/using/agents.md` first, then the English page), to the `--kind` list in both CLI references, and to the `agents` list on the home page, `website/src/pages/index.astro`. If its `reports_at_startup` is `false`, add it to the Agents the troubleshooting page names as sending no state before their first prompt, in both languages. Record the CLI version, the hook schema it was built against, and which platforms have run a real session through the whole chain in `docs/research/additional-agent-hooks.md`.

## Its Chat

An Agent's `chat` says how Condr starts it for a Chat (ADR 0115): the protocol, the arguments, the oldest version tested, and whether a conversation is handed over between a Chat and a terminal. Claude Code and Codex have adapters of their own; every other Agent goes through the Agent Client Protocol, `crates/condr-server/src/server/chats/acp.rs`, which names no Agent. What one does beside the specification is data in its `AcpSpec`; write a field for a difference you saw in a recording, never for one you expect.

It opens to people once the real CLI passes **the opening list**, with a fake model and without an account:

1. a streamed answer
2. a permission allowed, and one denied
3. an interrupt
4. a question, where it has them
5. the conversation goes on after a Server restart

To get there:

- Give the CLI a class in `script/chat-e2e/chat_e2e.py` with its configuration for the fake model, a home of its own and nothing of the person's, and its tool calls a script in `fake_model.py`. Look for a base URL or a model provider in its documentation before you call it impossible: Antigravity CLI has one. A CLI that cannot be pointed at a fake model stays `None`, with that as the reason.
- `chat_e2e.py record <cli>` writes its recordings, `crates/condr-server/tests/chat_recordings/README.md` says how to read them. Add it to the stand-in's `Cli` in `crates/condr-server/tests/fake_agent/bin.rs`, and to the replays in `chats/acp/tests/scenarios.rs`: each recording is played live and loaded again, and both are compared.
- `cargo test -p condr-server --features fake-agent --test chats` then runs a real Server's tests on it, the list among them.
- Say in the spec which version was tested, as `oldest`. Try older ones when people have them, and name the first that passes.

An Agent whose Chat may say `hands_over` also passes **the handover list**, on one Unix and on Windows:

1. a Turn in the terminal is remembered in the Chat
2. a Turn there and back in the terminal leaves both
3. after each handover the old process and its children are gone
4. a handover that fails halfway leaves the conversation intact

Set `hands_over: true` in your checkout and run `chat_e2e.py handover <cli>`: with the CLI's hooks installed and a server of its own for it to start, a real Condr Server goes back and forth in one Pane. It runs on macOS, Linux and Windows. An Agent that fails has a Chat without the switch.

Record what was tested, and what was found, in [chat-agents.md](../research/chat-agents.md), and add the Agent to the table on the website's Chats page, `website/src/content/docs/docs/using/chats.md` and its `zh-cn` twin.

## Check it

- `cargo test -p condr-core` covers the spec table, process recognition and the snapshots.
- `cargo test -p condr-gui` covers the mark: its asset test fails when `CONDR_ICON_PATHS` or the `load` match misses it.
- `script/agent-e2e/run.sh <id>` runs the CLI through a real Session in a throwaway Docker container, on the model the host's Codex config names, and nothing touches the host: hooks, `agent start`, a turn watched from `Working` to `Idle`, the session ID, `agent prompt --wait`, resuming after `server restart`, and a permission prompt. `CONDR_VERSION=local` tests this checkout, built for Linux in a throwaway Rust container; otherwise it tests a release, nightly unless `CONDR_VERSION` names another. A new agent needs its install line in `script/agent-e2e/Dockerfile` and its model configuration in `e2e.py`'s `PROFILES`; its report row goes into `docs/research/additional-agent-hooks.md`.
- Run one real session in a Condr Pane: install the hooks from Settings, start the CLI, submit a prompt, and watch the sidebar go from `Working` to `Idle`. On Windows, the shell that runs the hook command decides whether a quoted path needs PowerShell's call operator, so check the hooks run there too when the CLI uses PowerShell.
- A gap in real-session coverage is a known limitation to record, not a reason to change the agent's level.
