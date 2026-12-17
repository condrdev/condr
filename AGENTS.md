# AGENTS.md

Guidance for coding agents working in this repository.

## What Condr is

**Condr** (short for *conductor*) is a native multi-agent GUI. It orchestrates several coding-agent CLIs (Claude Code, Codex, OpenCode, …) side by side, each running in its own terminal pane, and shows their state at a glance.

The design bet: embed the vendor's own agent CLI as a subprocess instead of re-implementing a chat loop, and render everything with a native GUI instead of a webview. That keeps Condr cross-platform, light, and fast while staying easy to pick up.

## Tech stack

- **Rust** + **[GPUI Kit](https://github.com/longbridge/gpui-kit)** (re-exports GPUI, the base layer, components and assets)
- Agent backend: native agent CLIs embedded as subprocesses; Condr never runs its own conversation/tool loop

### Decided choices

- **License: Apache-2.0.** Only borrow ideas from GPL-licensed terminal implementations; never copy their code.
- **VT emulation: libghostty-vt** (ADR 0051), Ghostty's terminal core behind its C API, wrapped by `condr-ghostty-vt`: bindings generated from the official headers by `script/update-libghostty-vt.sh`, a thin safe layer, and the only `unsafe` the VT needs. Its `build.rs` compiles the pinned Ghostty source with Zig, always ReleaseFast, so every machine that builds the Server or the GUI needs the Zig version its manifest names (install it with mise); the Zig packages Ghostty's own mirror does not carry are vendored in `crates/condr-ghostty-vt/vendor/`, which the update script writes; `CONDR_GHOSTTY_VT_SKIP_NATIVE` skips the native build for cross-target Clippy. libghostty-vt sets macOS 13 as the floor, so `.cargo/config.toml` builds everything for it. Keys for a program that negotiated a keyboard (kitty flags or modifyOtherKeys), mouse, paste and focus reports go through its encoders; keys for any other program stay Condr's legacy encoder in `condr-core/src/terminal/encode.rs`, since Ghostty's follows fixterms. A Pane's search is the library's too, kept on its terminal and moved on a bounded step each time a frame is taken; the GUI's find bar only sets the needle and steps through matches (ADR 0077).
- **PTY: `portable-pty`** (Unix pty / Windows ConPTY). On Windows `condr.exe` loads Microsoft's ConPTY, the `conpty.dll` and `OpenConsole.exe` that `condr-server`'s `build.rs` pins and puts beside it and the packages ship, not the one Windows has, which drops OSC answers and answers DA1 itself (ADR 0056).
- **Async: `tokio` in server/core; the GPUI executor in the GUI.** The two talk only through the protocol.
- **Transport: versioned binary protocol over transport adapters.** Frames are Protocol Buffers (`prost`), varint length-delimited, from the `.proto` files in `proto/condr/v1/`, which `condr-core`'s `build.rs` compiles with `protox`; generated types stay inside `protocol::pb` and convert to the domain types at the boundary (ADR 0028). Every request a Client waits on an answer for is a Call: a method of its domain's `service`, sent as `ClientMessage.call` with the Server, Session and an id, answered once with a `Reply` holding the response or a `Failure{kind, message, details}`, or, for a watch, a method that returns a `stream`, with an update per `Reply` until the final one; `build.rs` generates the method list, the Server's `<Service>Call` enums with their `Respond<T>` or `Watch<T>`, and the Client's `Answer` from the services, and `condr-client`'s connection keeps the Calls in flight. A 0.3.3 peer gets the old flat members through `protocol::compat` alone (ADR 0104). The handshake (`protocol::handshake`: `ClientHandshake`, `Welcome`, `Refusal`) is frozen by field number and carries each binary's `build_identity()`; a different build only warns (ADR 0027). The protocol is a range, not an equality: each side names the oldest peer protocol it works with, fields and oneof members are only added, a newer peer's unknown enum value decodes to its documented fallback and an unknown oneof member makes the enclosing message unknown, never a disconnect (ADR 0028). Locally, `interprocess` Unix domain sockets / Windows named pipes; remotely, the same protocol over a TCP endpoint. Every TCP connection is authenticated and encrypted with WireGuard-style `Noise_IKpsk2` (`snow`) using mutual static keys; new devices pair with a one-time invite (ADR 0011). Capability-based authorization comes later. SSH connections run the system `ssh -T` to execute `condr server bridge` remotely and forward the remote private socket; SSH handles auth and encryption (ADR 0015), and on Unix Condr adds OpenSSH connection sharing unless the user's own config already names a `ControlPath`. The `condr` CLI reaches a saved Device directly with `--device <name>` from the same `[[client.servers]]` list the GUI writes; no Server proxies another (ADR 0022). The Server only exposes a local private endpoint by default and never listens on the public internet.
- **Persistence: protobuf** for the Session Snapshot and the GUI state file (ADR 0028), **TOML** for config, and **SQLite** for what a Server keeps in a database, its Tasks (ADR 0068), the repository commands the person approved (ADR 0084), and its Teams and their runs (ADR 0082): one file, `server.sqlite`, with a table per part, `rusqlite`, bundled, behind `condr-server`'s `store` feature, which the `condr` binary has and only `condr-gui`'s in-process test Servers add; one writer thread writes every part off the Server's lock. Its schema is refinery migrations in `crates/condr-server/migrations/`: add one, never edit one that has shipped. Only the Server opens it, one per endpoint as the Snapshot is, held exclusively; the GUI and the CLI reach Tasks and Teams through the protocol. Every `config.toml` read and write goes through `condr_core::{read_config_value, update_config_values}` (one cross-process lock, format-preserving edits); no crate parses or writes the file on its own.
- **Workspace-relative paths: `relative-path`.** Every path the protocol, Session and Git layer name relative to a Workspace root is a `RelativePathBuf`: `/`-separated on every platform, so a Windows client and a Linux Server agree. Only the Server turns one into a native path with `to_path(root)`; absolute paths such as the Workspace root stay `PathBuf`.
- **Terminal rendering: a custom GPUI element.** This is the largest home-grown piece; GPUI Kit has no terminal component.
- **Layout: GPUI Kit's Dock** (`gpui_kit::component::dock`), mapped onto the workspace/tab/pane model.
- **Agent CLIs: official only, one spec per agent** (ADR 0035). Each supported CLI is a module `condr-core/src/agent/<id>.rs` holding one `AgentSpec`, fully supported, fully supported through its own reports (ADR 0071) or recognized only; `docs/agents/adding-an-agent.md` lists what adding one touches. No user-defined agents.
- **Agent state detection: only from the agent CLI itself** (ADR 0014, ADR 0044). The process table identifies the agent. A CLI that speaks the Program Status Protocol reports over OSC 7501 on its own PTY, and the VT answers its `OSC 7501 ; ?` query in stream order, ahead of its DA1 reply; otherwise `condr agent-hook` writes hook events back to the controlling terminal as OSC 777. The VT parses both and hands them to the Server, which drives `AgentState` (`Unknown`, `Idle`, `Working`, `Blocked`, `Done`, `Error`); once a Pane's agent has reported over OSC 7501, its hooks only supply the session ID. Nothing reported means `Unknown`; there is no screen-text classification. `Blocked` and `Error` carry what the agent said as `detail`, shown in the sidebar, the OS notification, the CLI JSON and the "Needs you" list (ADR 0024). A `Done` any Client has looked at shows as `Idle` everywhere; the Server keeps that bit (ADR 0052).
- **Git: `gix` (gitoxide, pure Rust).** All read-only queries and worktree add/remove go through the gix API. Never shell out to `git`, never add git2 (libgit2 C dependency). Two places run a `git` command: Clone Repository, which types `git clone` into the new Workspace's first Pane for the person's own git to run there (ADR 0059), and `GitRepository::fetch`, which runs the person's own `git fetch` before a worktree starts from a remote branch, so their credential helpers, proxy and ssh configuration apply, never prompting (ADR 0083). Worktrees are made, removed and pruned by gix's own `Repository::add_worktree`, `worktree::Proxy::remove` and `Proxy::is_prunable` (ADR 0099); Condr only makes the branch and writes its upstream first.
- **Syntax highlighting: syntect + `two-face`** (ADR 0032). The Preview Pane, rendered Markdown and the Diff Pane highlight through `condr-gui/src/app/syntax.rs`, which runs the Sublime syntaxes bat curates on Oniguruma behind GPUI Kit's `InputHighlighter`, code block and `Diff` seams and colours them with the Highlight theme chosen under Settings > Appearance; `cargo xtask code-themes` vendors the themes two-face lacks. Do not re-enable Kit's `tree-sitter-*` features: the grammars were half of the GUI binary. Nor its `syntect` feature: the Diff Pane hands Kit's `Diff` this highlighter instead (ADR 0046).
- **Logging: `tracing`** (ADR 0019). `condr-core` takes only the facade; the subscriber, daily rolling non-blocking file appender and panic hook live in `condr-host`'s `logging` module, which `condr server run` and the GUI both call. `CONDR_LOG` is an `EnvFilter` string. Per-chunk and per-frame paths (PTY reads, VT parsing, frame publication, `prepaint`/`paint`) carry `debug!`/`trace!` only; `info!` and above belong to lifecycle, Agent state, recovery, configuration and errors. No `thiserror`/`anyhow`.
- **Panics: one on a Pane's thread ends that Pane, a poisoned Server lock ends the Server** (ADR 0053). A Pane's own threads (reader, writer, resizer, child watcher) start through `TerminalRuntime::start_thread`, which turns a panic into the Pane's `Exited`. Any other thread takes a Pane's lock with `lock_pane` and treats a poisoned one as the Pane having ended, never reading through it. Server-level locks (Server state, Snapshot worker, lifecycle, layout, Git activity, settings write) are taken with `.or_abort()`: a poisoned one aborts the process, and the GUI's reconnect restarts it from its Snapshot. A thread that holds no lock catches its own panic and drops only its work: a Pane's monitor ends the Pane, its probe shows the Agent `Unknown`, the Git watcher skips that scan, and a request worked off the Client's loop goes through `answer_or_fail`. Locks stay std `Mutex`; no `panic = "abort"`.
- **Errors are shown where they belong** (ADR 0020). A connection state lives on its Device: the sidebar mark, a veil over the frozen Panes while the GUI retries after a two-second grace, and a dedicated page once it gives up or nothing is open, with the Device's Workspaces gone from the sidebar. A failed operation is one `Condr::report_error` toast with Copy. A validation failure sits under its field; dialog callbacks return `Result<(), String>`. Nothing goes into a shared error string, and the Welcome page never carries a failure.
- **Interface text: rust-i18n, English and Simplified Chinese** (ADR 0066). Every word the GUI writes goes through `rust_i18n::t!` with a semantic key (`connection.title.connecting`) whose `en` and `zh-CN` text sit together in `crates/condr-gui/locales/<area>.yml`; a sentence is one message with `%{name}` arguments, never fragments, and a count picks `.one` or `.other`. The Chinese follows `CONTEXT.md`'s interface terms and the ADR's style. Text the GUI only relays stays as it came: a Server's or the system's error, an Agent's `detail`, logs, product names. Tests run in English, never call `set_locale`, and never find an element by its text; `i18n.rs` fails on a missing translation, an unknown key or an unused one.
- **Dependencies: declare only `gpui-kit = "1.0"` from crates.io.** Use `gpui_kit::*` for GPUI types, `gpui_kit::component` for components, `gpui_kit::assets` for assets; create the app with `gpui_kit::application()` and initialize with `gpui_kit::init(cx)`. Kit pins the official `gpui` crates it builds on; do not declare GPUI/platform/component/asset crates directly. The one exception is the GUI's HTTP client for the update check: GPUI gives the `HttpClient` trait and no client, so `condr-gui/src/http_client.rs` implements it over the `reqwest` the Server already builds, through `condr_host::http::client` with the proxy Settings sets, and `futures`, on the version GPUI already builds, turns the answer into GPUI's body (ADR 0029, ADR 0038). The second is `similar`, the line diff behind the Preview Pane's change marks, on the version Kit already builds for its `Diff` (ADR 0050). The third is `objc2-core-graphics` on macOS, which tells left Option from right for Option as Meta, on the version Kit already builds for GPUI's macOS backend (ADR 0063). The fourth is `rust-i18n`, whose `i18n!` and `t!` the GUI's own messages need, on the version Kit already builds for its components' strings, and the fifth `sys-locale`, which reads the system's preferred languages for the GUI's default, on the version Kit already builds for GPUI's Linux text system (ADR 0066). The sixth is `jiff`, for Git Graph's dates in local time and the days its date filter picks, on the version Kit already builds for its date picker (ADR 0079). The seventh is `skrifa` and `fontdb` on Linux, which find the installed fonts whose embedded bitmaps GPUI's Linux rasterizer panics on, so the terminal draws with its bundled font in their place, on the versions Kit already builds for GPUI's SVG rendering; the GUI's tests take `skrifa` on every platform (ADR 0101). GUI tests use `gpui-kit/test-support`.

### Architecture and repository layout

Condr has been a separate server/client system from the first version. "Local" is not another backend: the GUI simply discovers or starts the same `condr server` on this machine and connects to it. One machine runs exactly one Server. It always listens on a local private socket and, when `[server] listen` is configured, on one extra TCP address; both serve the same Session (ADR 0013). All orchestration lives in the Server, so the CLI and the Server are the same binary `condr`. The GUI is a separate binary `condr-gui` and is just one Server client:

```
crates/condr-core    # domain, protocol, PTY, VT, agent detection, Git — no GUI deps, testable headless; the `runtime` feature gates PTY, VT, Git, process table and the desktop's files
crates/condr-ghostty-vt  # libghostty-vt (ADR 0051): the bindings, the safe layer over what Condr calls, and the `build.rs` that compiles it with Zig; `condr-core`'s `runtime` feature links it
crates/condr-client  # what a Client does with a Server short of drawing it: Device key, both ends of TCP (Noise) and Peer-to-peer, `ClientConnection`, the connection's threads and `SessionModel` (ADR 0039)
crates/condr-host    # what a Client on a desktop needs from its own machine: `Endpoint` and its streams (local socket, SSH, `Tunnel`), finding and starting this machine's Server, `[[client.servers]]`, the Device key file, logging, Autostart, the HTTP client (ADR 0100)
crates/condr-server  # builds `condr`: the Server process (`condr server …`) and CLI subcommands; owns Session, terminal runtime, persistence and the listeners
crates/condr-gui     # builds `condr-gui`: pure client over `condr-client` and `condr-host`, connects to one or more servers, renders with GPUI; links `condr-server` only for its tests
crates/condr-mobile  # the Companion's one library: a uniffi layer over `condr-client` that the iOS and Android apps link (ADR 0039)
crates/xtask         # `cargo xtask <command>`: the generators of committed files (platform icons, licenses.md, Android agent marks, code themes, file icons); in no shipped binary
mobile/              # the Companion's apps: ios/ (SwiftUI; `project.yml` is the XcodeGen source of its project, with the CondrKit package and SwiftTerm) and android/ (Jetpack Compose with Material 3 Expressive, a Gradle project whose `condr` module runs the build script itself; ADR 0048); `script/build-mobile.sh` builds their library
assets/              # one copy of everything the GUI, packaging, README and website share: brand/ (logo and its generated icons), agents/ (agent CLI marks), screenshots/
```

Closing the GUI only disconnects. The server, PTYs, agents and Session keep running; reopening the GUI reconnects to the existing local server first. Stopping the server is an explicit action.

### Website (`website/`)

[condr.dev](https://condr.dev) lives in `website/`: Astro + Starlight, pnpm. `website.yml` builds it and uploads `dist/` to the Cloudflare Pages project `condr` (Direct Upload, not connected to GitHub) as two sites: condr.dev is the latest release, built from its tag when `release.yml` or `companion.yml` publishes, so its docs never describe what users cannot install yet; next.condr.pages.dev is `main`, the nightly's docs, rebuilt on every push that touches `website/**`, `assets/**` or the install scripts, with a banner saying so and `noindex`. Docs for a feature land with it on `main` and reach condr.dev with the release. It is documentation, not part of the Rust build: `ci.yml` ignores it, and `website/README.md` has its own commands. `https://condr.dev/install.sh` and `install.ps1` are `script/install-condr.sh` / `.ps1`, and the logo and agent marks come from `assets/`; `prebuild` copies them into `website/public/` (gitignored), so edit the originals, never `public/`. The hero screenshot is imported from `assets/screenshots/` so Astro can optimize it.

### Development environment (two machines)

- **Linux server (arm64, headless):** all condr-core development and tests (`cargo test/clippy` need no display). The GUI cannot run here.
- **Windows laptop:** native GUI builds and manual verification (GPUI does not cross-compile), plus the ConPTY path.

### Pre-release compatibility policy

- The project is unreleased. Breaking changes are allowed; backward compatibility is not required.
- Prefer the simplest final design with clear boundaries. Do not keep compatibility layers, migration paths or deprecated APIs just for old implementations.
- When breaking something, update in-repo callers, tests and source docs in the same change. Implement migrations only when the task explicitly asks for them.
- The few accommodations for installed releases that do exist are marked `compat(<version>):` in code, comments and tests, `<version>` being the last release that needs them, each naming what to delete and the ADR that introduced it; `rg "compat\("` lists them all. Delete each once that release no longer updates in place.

### Commit subjects are release notes

git-cliff turns every `feat` and `fix` subject into a line of the next release's notes (`cliff.toml`, `docs/releases.md`). Write that subject as what a user notices ("closing a Pane ends every program it started"); a change no user notices takes `refactor`, `test`, `chore`, `ci` or `docs`.

## Common commands

```bash
cargo build            # build
cargo run              # run
cargo test             # all tests
cargo test <name>      # one test
cargo clippy           # lint
cargo fmt              # format
script/isolated/isolated.sh start   # a Server and GUI from target/debug, apart from the ones in use; isolated.ps1 on Windows
```

## Architecture principles

- The GUI only orchestrates and renders; the conversation/tool loop belongs to the embedded agent CLI subprocess.
- The server is the sole owner of Session, PTY, VT, agent and Git/worktree runtime; local and remote GUI features use the same protocol. On reconnect a client first fetches the authoritative Server/Session structure snapshot and each Pane's live terminal view, then subscribes to incremental events. Closing the GUI never stops the server or its children.
- Stay light: no webview, no unnecessary dependencies.
- Modules within a crate follow `docs/code-organization.md`: which module owns what, where a new piece goes, and where its tests live. Read it before adding a module or a Server request; a request is answered by its domain's module, never inside the connection's `handle_client` match.
- GUI sizes: a length that text flows into (row heights, label widths, indents, menu widths) is `rems`, so it follows the interface font; pure geometry (hairlines, drag handles, icon slots, widths the user dragged, insets that mirror platform or Kit pixel constants, Dock pixel arithmetic) is `px`. Both are logical pixels; DPI scaling is GPUI's.

### Terminal rendering performance requirements

The terminal is Condr's core surface. It must feel as smooth as a native terminal; stutter is not a cosmetic issue to defer. While a representative agent CLI (especially Codex) streams output and redraws spinners/animations, mouse drag-selection, keyboard input, scrolling and Pane operations must stay responsive, targeting 60 Hz display cadence with no backlog of stale frames.

- A PTY read chunk is a terminal-state wakeup, not a GUI frame that must be shown one-for-one. The Server must coalesce consecutive wakeups, publish the latest state, and never drop the final/exit frame. An unbounded queue of old `TerminalView`s must not add input latency.
- The GUI consumes terminal events in batches and drops or overwrites stale intermediate visual states; control, lifecycle and layout events stay reliable and ordered.
- Terminal visual updates use a per-client stream independent of the reliable Session event cursor: each client writer has exactly one droppable batched visual slot, and reliable messages take priority. The client's baseline advances only after a visual frame is successfully slotted; when the slot is full, only record the Panes that need refresh, and after the writer drains, regenerate the latest frame from the Server's authoritative VT state. Bootstrap must clear queued visual frames and reset the baseline; when the GUI detects a revision gap it requests exactly one new Bootstrap.
- A small terminal change must not invalidate the whole-screen shaping cache. Invalidate by actual cell/row/run content and style; avoid per-frame whole-screen string allocation, whole-screen shaping and needless per-cell paint. When full views become the bottleneck, add per-client baseline/damage deltas while keeping reconnect bootstrap correct.
- Pure GUI interactions such as an in-progress drag-selection stay local to the Client. Once the drag ends, the selection is handed to the Server's VT tracking (it scrolls with output and clears on resize/alt screen); view frames carry the selection clipped to the viewport, and the Client draws it and uses it for copy. Rendering caches for unchanged content must be reused during continuous output too, not just on a static screen.
- The ordinary dev command `cargo run -p condr-gui` must also have a usable frame rate. Do not remove the dev-profile optimizations in the root `Cargo.toml` for GPUI, text shaping and Condr hot paths (the VT's native library always builds ReleaseFast) unless an equivalent replacement is in place and verified on Windows.
- Performance changes must at least cover: burst wakeups coalescing to the latest revision, the final frame never dropping, unchanged cells not being re-shaped across revisions, and real GPUI drag-selection. A single drag-selection test on a static terminal is not enough; Windows acceptance also requires manually observing interaction and frame rate under representative agent animation / high-frequency output.
- Before optimizing, locate the real hot spot among parse, snapshot/serialization, event queue, prepaint/shaping and paint. When studying other terminal renderers for ideas, respect the license boundary above: Condr is Apache-2.0, so GPL code may only inform the approach, never be copied.

## Agent skills

### Issue tracker

GitHub Issues via the `gh` CLI. See `docs/agents/issue-tracker.md`.

### Triage labels

Five default labels: needs-triage / needs-info / ready-for-agent / ready-for-human / wontfix. See `docs/agents/triage-labels.md`.

### Domain docs

Single context: root `CONTEXT.md` + `docs/adr/`. See `docs/agents/domain.md`.
