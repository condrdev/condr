# Condr

<p align="center">
  <img src="assets/brand/condr.svg" alt="Condr" width="64" />
</p>

<p align="center">
  <b>The workspace for coding agents</b>
  <br />
  One window for every agent, local and remote. Disconnect anytime, pick up where you left off.
</p>

<p align="center">
  English · <a href="README.zh-CN.md">简体中文</a>
</p>

<p align="center">
  <a href="https://github.com/condrdev/condr/releases/latest"><img src="https://img.shields.io/github/v/release/condrdev/condr?label=version&color=brightgreen" alt="Latest version" /></a>
  <a href="https://condr.dev/download/"><img src="https://img.shields.io/badge/platform-macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-blue" alt="macOS, Windows, and Linux" /></a>
  <a href="https://condr.dev/download/"><img src="https://img.shields.io/badge/supported-iOS%20%C2%B7%20Android-blue" alt="iOS and Android apps" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue" alt="Apache 2.0 license" /></a>
</p>

<p align="center">
  <img src="assets/screenshots/hero-with-phone.png" alt="Condr connected to local and remote Servers, running Claude Code and Codex side by side, with the mobile app to manage agents from anywhere" />
</p>

Condr is a lightweight app built for running many agents together and managing their terminals. Run Claude Code, Codex and any command-line program side by side in one window, on your own machine or on a remote server.

Condr has two parts:

- **Server**: a service that stays running in the background. It hosts every terminal process and every agent's state, so background work never hangs up, even when you close the window or the network drops.
- **Client**: a fast, native desktop app. It's a view you can attach at any time, and it connects to and manages several Servers from one place.

## Features

- **Stays running** — Close your laptop or lose the connection, and your agents and long-running tasks carry on. Reconnect any time and pick up right where you left off.
- **Remote access** — No more switching windows: see every local and remote agent in one place. SSH, Direct and zero-config P2P with NAT traversal are built in.
- **Agent status** — The sidebar shows what each agent is doing. Condr notifies you when an agent finishes a task.
- **Agent driven** — Agents can drive Condr in turn: create panes on their own, hand out tasks across panes, and talk to other agents. Set up a Team, and its lead agent brings in agents from other vendors and passes work between them.
- **Worktrees** — Give each agent a git worktree of its own. Condr copies your ignored files, runs your setup before the agent starts, and cleans up when you remove it.
- **Real terminals** — Real terminals built on Ghostty's terminal core keep the whole native shell ecosystem, and paste a screenshot across devices in one step.
- **Chat** — Open an agent as a Chat on desktop or phone, with your own account and settings: read answers, tool calls and diffs, answer permission requests with buttons, attach files, and queue messages. Search and continue past conversations, or continue the same one in a Chat or a terminal with agents that support it.
- **Smooth** — Native from end to end, written in Rust with no Electron. Small and responsive, even while agents are busy.
- **Mobile app** — Manage your agents from your phone wherever you are: open any pane to read or reply, even away from your computer.

## Install

Pick what to install for where you'll use it:

- **Your everyday dev machine**: install the **Desktop App** (Server included, works out of the box).
- **A remote server or cloud host**: install the **Headless Server** (command line only, no graphical interface).
- **Your phone**: install the **Mobile App** and pair it with your computers.

> [!TIP]
> Keep the Client and the Server on the same version. For the latest features, download the [Nightly](https://github.com/condrdev/condr/releases/tag/nightly) build, published automatically every day.

### Desktop App

Install it on the computer you work at (Server included, nothing else to set up).

Download the installer for your platform from the [latest release](https://github.com/condrdev/condr/releases/latest):

| Platform             | Package  |
| -------------------- | -------- |
| Linux x86_64 / arm64 | AppImage |
| macOS Apple Silicon  | `.dmg`   |
| Windows x86_64       | `.exe`   |

### Headless Server

Install it on the device where you want to run agents remotely (only the `condr` command-line tool, no graphical interface).

Run the install command in a terminal:

| Platform             | Install command                                 |
| -------------------- | ----------------------------------------------- |
| Linux x86_64 / arm64 | `curl -fsSL https://condr.dev/install.sh \| sh` |
| macOS Apple Silicon  | `curl -fsSL https://condr.dev/install.sh \| sh` |
| Windows x86_64       | `irm https://condr.dev/install.ps1 \| iex`      |

### Mobile App (early preview)

Install it on your phone, then pair it with each computer running Condr:

| Platform         | Install                                                                                   |
| ---------------- | ----------------------------------------------------------------------------------------- |
| iPhone (iOS 26+) | [App Store](https://apps.apple.com/app/condr/id6822124264)                                |
| Android 10+      | APK from the [Companion releases](https://github.com/condrdev/condr/releases?q=companion) |

See [Mobile app](https://condr.dev/docs/using/mobile/) in the docs for pairing.

## Quick Start

Try Condr's core workflow in 30 seconds:

1. **Create a Workspace**: open Condr, click **New Workspace** in the sidebar and choose your project folder.
2. **Start an agent**: in a terminal pane, run the command-line agent you usually use (such as `claude` or `codex`).
3. **Turn on agent status**: under Settings › Agent integrations, install Condr's hooks for the agents you already use, and the sidebar shows live whether each agent is thinking, done, or waiting on a question or a permission.

**More guides**: see the [Condr docs](https://condr.dev/docs/start/getting-started/) for remote connections, agent automation, keyboard shortcuts and everything else.

## Connect to a Remote Device

Condr manages every agent task, local and remote, across machines from a single window. Running the work on a remote server frees your agents from the limits of your local workstation, so they keep going through reboots and network drops.

- **SSH**: for remote servers or cloud hosts you already reach with OpenSSH. Reuses your existing configuration as is.
- **P2P**: for networks where both sides sit behind NAT or a firewall with no public IP. Connects directly through hole punching when it can, or through an encrypted relay when it can't.
- **Direct**: for servers with a fixed IP or reachable directly on the LAN. All traffic is end-to-end encrypted with `Noise_IKpsk2`.

See [Remote connections](https://condr.dev/docs/using/remote/) in the docs for the setup steps.

## Development

Building needs Zig at the exact version `crates/condr-ghostty-vt/ghostty.toml` names (`zig = "…"`), which compiles `libghostty-vt`; install it with [mise](https://mise.jdx.dev), e.g. `mise use zig@<version>`.

```bash
git clone https://github.com/condrdev/condr
cd condr
cargo build
cargo run -p condr-gui

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --features condr-gui/test-support -- -D warnings
cargo test --workspace --features condr-gui/test-support
```

## Acknowledgements

Condr stands on these projects:

- **[GPUI](https://www.gpui.rs)**: the UI framework from the Zed team.
- **[GPUI Kit](https://github.com/longbridge/gpui-kit)**: the component library Condr builds on.
- **[Ghostty](https://github.com/ghostty-org/ghostty)**: its `libghostty-vt` library is the terminal emulation core.

## License

[Apache License 2.0](LICENSE)
