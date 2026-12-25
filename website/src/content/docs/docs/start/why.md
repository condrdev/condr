---
title: Design goals and use cases
description: Condr's use cases, core design goals, feature comparison with terminal multiplexers, and non-target scenarios
---

Condr is a native desktop and cross-device workbench for working with multiple command-line Agents. A background Server owns the terminal processes, while clients present Agent states, layouts, and code changes in one place.

## Use cases

- **Parallel Agents**: running multiple command-line Agents simultaneously across Workspaces, Tabs, and Panes in one window, isolating branches with Managed Worktrees, and tracking finished or blocked Agents from the sidebar.
- **Multi-device distribution**: managing terminals, files, and changes across local computers, cloud hosts, GPU development boxes, and internal servers from a single interface.
- **Monitoring and replying away from the desk**: receiving push notifications on the mobile app when an Agent finishes, fails, or needs confirmation, then reading terminal output and replying from the phone.

## Design goals

- **Server-owned terminal processes**: the Server holds all terminal processes, Agent states, and the Session Snapshot, while windows act strictly as views. Each computer runs one background Server (`condr server`), and the desktop app (`condr-gui`), CLI, and mobile app connect as clients. Closing a window does not stop background processes, reconnecting after a network drop restores the screen, and multiple clients can connect concurrently with independent views.
- **Direct execution of official CLIs**: Condr runs official Agent CLIs directly without rewriting the conversation loop or proxying model API requests. Official CLIs such as Claude Code, Codex, and OpenCode run as native subprocesses, in a terminal or, as a [Chat](/docs/using/chats/), through the structured protocol the CLI provides, preserving their local configuration, context management, permission prompts, and tool ecosystems.
- **Report-based Agent states**: states come exclusively from each Agent's own reports, with no regular-expression matching or screen-text parsing. States and wait reasons arrive via the Program Status Protocol (OSC 7501), official lifecycle Hooks (OSC 777), or, in a Chat, the CLI's structured protocol; an Agent that has not reported shows as Unknown.
- **Native interface**: Condr is written in Rust with GPUI for the desktop interface and uses Ghostty's `libghostty-vt` as its terminal core. It does not depend on Electron or WebView.
- **Connection methods and privacy**: remote access supports SSH, Direct (TCP with mutual Noise encryption and authentication), and Peer-to-peer. Peer-to-peer connects across NAT without a public IP or port forwarding. Condr requires no account and collects no telemetry.

## Comparison with terminal multiplexers

The table below compares Condr with a standard terminal multiplexer setup (`SSH + tmux`):

| Capability | SSH + tmux | Condr |
| :--- | :--- | :--- |
| Background persistence | Yes | Yes |
| Agent states | No | Yes (reported via Program Status Protocol or Hooks, with wait reasons and notifications) |
| Multi-device aggregation | Requires separate setup | Yes (one sidebar aggregates local and remote Devices, Workspaces, and Agents) |
| NAT traversal | Requires separate setup | Yes (built-in Peer-to-peer connections) |
| Change review | No | Yes (built-in Diff Pane, Preview Pane, Git History, and Git Graph) |
| Mobile app | Requires separate setup | Yes (iOS and Android apps with push notifications and terminal access) |

## Non-target scenarios

The following requirements are outside Condr's current scope; see the [Roadmap](/docs/help/roadmap/) for status and plans:

- **Web client**: Condr ships native desktop and mobile apps and provides no browser-based client.
- **Chatting with a model directly**: a Chat is an interface to an installed Agent CLI, which provides the sign-in and the models; Condr calls no model API itself.
- **Built-in browser**: a built-in browser is listed only under long-term plans and is not included in current releases.

## Related documents

- [Getting started](/docs/start/getting-started/): desktop app and Headless Server installation and First-run setup
- [Core concepts](/docs/start/concepts/): hierarchy of Device, Server, Session, Workspace, Tab, Pane, and Agent
- [Remote connections](/docs/using/remote/): SSH, Direct, and Peer-to-peer connection setup
