---
title: Architecture
description: Process model, crate structure, terminal rendering and protocol mechanisms, persistence files and code entry points
---

Condr splits the runtime and the graphical interface into two processes. The Server hosts terminals, Agents and the Session; the desktop window acts solely as a Client connected to the Server. This page is intended for developers reading or modifying the Condr codebase.

## Process model

- **One Server per machine**: the Server always listens on a private local socket (a named pipe on Windows). When `[server] listen` is configured, it opens an additional TCP port for Direct connections; when Peer-to-peer is enabled, it accepts Peer-to-peer connections as well. All entry points access the same Session.
- **Shared binary for Server and CLI**: `condr server …` manages the Server; all other subcommands connect to the Server as clients.
- **Separate window Client**: on startup, `condr-gui` probes the local Server first. If no Server responds, it launches one in the background through a small Supervisor process that restarts the Server if it crashes. Closing the window only disconnects; the Server, terminals and Agents continue running unless the app is [set to stop them on quit](/docs/start/install/#stop-on-quit).
- **Single desktop app instance**: on startup, the desktop app locks `condr.lock` in the runtime directory. If the lock is already held, the new instance exits immediately.

## Crate structure

| Crate | Artifact | Responsibilities |
| :--- | :--- | :--- |
| `condr-core` | Library | Domain model, protocol, PTY and terminal emulation, Agent detection and Git. No GUI dependencies; testable without a display. |
| `condr-ghostty-vt` | Library | Bindings and safe wrapper over `libghostty-vt`, compiling pinned Ghostty source with Zig |
| `condr-client` | Library | Shared client communication layer: connections, encryption, Peer-to-peer and the Session read model, shared by the desktop app and mobile app |
| `condr-host` | Library | Host-machine capabilities for desktop clients: finding and starting the local Server, local socket and SSH transport, saved Devices, Device key, logging and start at login |
| `condr-server` | `condr` | Server process and CLI, managing the Session, terminal runtime, persistence and connection listeners |
| `condr-gui` | `condr-gui` | Desktop window Client rendered with GPUI Kit, connecting through `condr-client` and `condr-host` |
| `condr-mobile` | Library | UniFFI layer linked by the iOS and Android apps, built on `condr-client` |
| `xtask` | Dev tool | Generates committed repository files such as icons, license notices and code themes; not shipped in releases |

## Terminal frames

1. The Server creates PTYs through `portable-pty`. On Windows it uses the ConPTY that Condr ships beside `condr.exe` instead of the system one, which withholds the terminal's color and status replies from programs. Each terminal's processes are placed in a separate Job Object, so closing a Pane ends the processes started inside it.
2. PTY output is parsed by Ghostty's terminal core, `libghostty-vt`.
3. During parsing, non-display sequences are handed to the Server: OSC 7 updates the working directory, OSC 7501 carries Program Status Protocol reports, and OSC 777 carries Agent events.
4. The Server coalesces wakeups at 60 Hz and re-reads only rows marked dirty by `libghostty-vt`: a full-screen change produces a complete frame, while partial changes produce only changed cells.
5. The Server generates frames relative to each Client's current baseline and sends them over the protocol.
6. The window renders the terminal with a custom GPUI element and caches text shaping results for unchanged content.

## Reliable events and visual frames

- **Reliable events**: layout changes, lifecycle events, Agent state and Git updates are delivered in order with a replay cursor so none are lost.
- **Visual frames**: terminal frames travel over an independent stream. Each Client has a single droppable frame slot, with reliable messages prioritized. When the slot is full, the Server records only which Panes require refresh; once the slot drains, it builds a fresh frame directly from the latest terminal state without replaying stale intermediate frames.
- **Reconnection sync**: after connecting, the window requests a Bootstrap (full structural snapshot plus each Pane's current frame) before subscribing to live events. If an event sequence gap is detected, the window requests a new Bootstrap.

## Agent state

1. Agents supporting the Program Status Protocol query the terminal with `OSC 7501 ; ?`; the Server replies ahead of the terminal emulator's response to the subsequent device-attributes query, after which the Agent writes an OSC 7501 sequence on its PTY on every state transition.
2. For other Agents, `condr agent hooks install` writes Hooks into the Agent's own configuration. When triggered, the Hook runs `condr agent-hook <agent> <event>`, reading the Agent's JSON payload and writing an OSC 777 sequence back to the controlling terminal.
3. The Server intercepts both sequences from the PTY stream and updates the Pane's Agent state to Unknown, Idle, Working, Blocked, Done or Error. Once an Agent reports over OSC 7501, its Hooks supply only the session ID needed to resume after a restart. Blocked and Error may carry a `detail` string describing what the Agent is waiting for or why it failed.
4. For an Agent in a Chat, the state comes from the structured protocol between the Server and the Agent's CLI, without Hooks or OSC sequences.
5. An Agent that has never reported remains Unknown. Condr never infers Agent state by parsing screen text.

Done is the state an Agent reports when a turn finishes. The Server adds a shared seen bit across all windows and phones: a Done state arriving while its Pane has focus, or whose Pane any Client focuses afterward, displays as Idle everywhere, including after restarting the desktop or mobile app.

## Connection types

| Type | Implementation |
| :--- | :--- |
| Local | Unix domain sockets or Windows named pipes via `interprocess` |
| Direct | TCP with `Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s` via `snow`; mutual static-key authentication, pairing new Devices with a one-time invite obtained via SPAKE2 when using a pairing code |
| SSH | Invokes system `ssh -T` to run `condr server bridge` on the remote Device and forward its private socket locally; authentication and encryption are handled by OpenSSH |
| Peer-to-peer | QUIC via `iroh`, dialing by Device public key with NAT hole punching and falling back to Condr relays (`relay.condr.dev`, `la.relay.condr.dev`) when direct paths fail |

Running `condr --device <name>` connects directly to a Device recorded in `[[client.servers]]` without routing through the local Server.

## Protocol

- **Encoding**: frames use Protocol Buffers with a varint length prefix and a 2 MiB maximum frame size. Definitions live in `proto/condr/v1/` and are compiled by `condr-core`'s `build.rs`; generated types remain internal to `protocol::pb` and convert to domain types at module boundaries.
- **Requests and responses**: every Client request is a Call targeting a method of its domain `service`. The Server answers once with the response or a `Failure` (`kind`, `message`, `details`); methods returning a `stream` push updates continuously until the final reply.
- **Handshake**: the Client sends `ClientHandshake` and the Server responds with `Welcome` (or a refusal reason on failure). Handshake Protobuf field numbers are frozen, and both sides exchange build versions during the handshake.
- **Compatibility**: each side declares the oldest peer protocol version it accepts. Fields and oneof members are added only and never removed; unrecognized enum values decode to the defaults documented in `.proto`; unrecognized oneof members cause the enclosing message to be ignored without disconnecting. When build versions differ under a compatible protocol, the window displays only a warning indicator.

## Persistence

| File | Format | Contents |
| :--- | :--- | :--- |
| `condr-server-<id>.snapshot` | Protocol Buffers | Session structure: Workspaces, Tabs, Pane layout and split ratios, working directories, Agent kind and resume session ID, the mode, model, effort, Fast mode and Ultracode set in a Chat, and worktree associations. Contains no terminal scrollback. |
| `server.sqlite` | SQLite | Tasks, Teams, group chats with their messages, approved repository commands, and for each open Chat its queued messages, who sent each message and answered each request, and its process. The conversation itself stays in the Agent's own records. Opened only by the Server |
| `condr-gui.state` | Protocol Buffers | Window position and size, sidebar widths, and per-Device and per-Workspace View state. Read and written only by the window; the Server never accesses it. |
| `config.toml` | TOML | Shared configuration file for desktop app, Server and CLI. All reads and writes go through `condr_core::{read_config_value, update_config_values}` under a cross-process file lock, preserving formatting. |

## Main dependencies

| Dependency | Purpose |
| :--- | :--- |
| `gpui-kit` | GPUI framework, UI components, Dock layout engine and assets |
| `libghostty-vt` | Ghostty terminal core: terminal emulation, VT parsing and kitty keyboard encoding, compiled from source with Zig |
| `portable-pty` | Cross-platform PTYs (Unix pty and Windows ConPTY) |
| `gix` | All Git queries and worktree creation and removal without linking libgit2. The `git` command runs in only two places: local `git fetch` before creating a worktree from a remote branch, and `git clone` typed into a terminal by Clone Repository. |
| `snow` | Noise handshake implementation for Direct connections |
| `spake2` | Password-authenticated key exchange behind pairing codes |
| `iroh` | Peer-to-peer QUIC transport and NAT hole punching |
| `syntect` and `two-face` | Syntax highlighting engine for Preview Pane and Diff Pane |
| `tracing` | Structured logging |
| `tokio` | Async runtime for Server and core; the window uses GPUI's built-in executor |

## Code entry points

| Area | Paths |
| :--- | :--- |
| Terminal rendering | `crates/condr-gui/src/terminal_element.rs`, `crates/condr-server/src/server/terminal_stream.rs`, `crates/condr-server/src/client_writer.rs` |
| Terminal input | `crates/condr-gui/src/app/terminal_input.rs`, `crates/condr-core/src/terminal/input.rs` |
| Protocol | `proto/condr/v1/`, `crates/condr-core/src/protocol.rs`, `crates/condr-server/src/server/client.rs` |
| Agent detection | `crates/condr-core/src/agent/`, `crates/condr-core/src/terminal/osc.rs`, `crates/condr-server/src/server/agents.rs` |
| Git and worktrees | `crates/condr-core/src/git.rs`, `crates/condr-server/src/server/workspace_git.rs` |
| Settings | `crates/condr-gui/src/app/settings.rs`, `crates/condr-gui/src/app/config.rs` |

Full module layout is documented in [`docs/code-organization.md`](https://github.com/condrdev/condr/blob/main/docs/code-organization.md).

## Build and test

```sh
cargo build                                  # build everything
cargo run -p condr-gui                       # run the desktop window; requires a display
cargo test --workspace --features condr-gui/test-support
cargo clippy --workspace --all-targets --features condr-gui/test-support -- -D warnings
cargo fmt --all
```

- **Zig version requirement**: `libghostty-vt` builds from source using the exact Zig version specified by `zig = "…"` in `crates/condr-ghostty-vt/ghostty.toml`, installable with [mise](https://mise.jdx.dev).
- **GUI build constraints**: GPUI does not cross-compile; the desktop window must be built natively on its target OS. `condr-core` and `condr-server` build and test without a display.
- **Dev build optimization**: the root `Cargo.toml` enables optimization for GPUI, text shaping, terminal emulation and Condr hot paths so `cargo run -p condr-gui` maintains a usable frame rate in dev builds.

Contribution guidelines are in [CONTRIBUTING.md](https://github.com/condrdev/condr/blob/main/CONTRIBUTING.md).

## Design decisions

Major architecture decisions are documented in the [ADR](https://github.com/condrdev/condr/tree/main/docs/adr) directory. Review the relevant record before modifying a module.
