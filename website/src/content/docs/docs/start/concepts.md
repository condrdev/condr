---
title: Core concepts
description: Condr's entity hierarchy, Session Snapshot recovery, and multi-client collaboration rules
---

Condr runs each vendor's native Agent CLI, in a terminal or as a Chat. A single Server hosts the processes, Agent states, and layouts, while client windows render views and handle interaction.

## Design principles

- **Official CLIs**: Condr does not take over the conversation loop. Agents such as Claude Code and Codex run as native subprocesses, inside a PTY or, as a [Chat](/docs/using/chats/), through the structured protocol the CLI provides, keeping their own configuration, context management, and toolchains.
- **Runtime and view separation**: the Server (`condr server`) owns terminal processes, Agent states, and the Session Snapshot. The desktop app (`condr-gui`) and CLI (`condr`) connect as clients. Closing a window does not stop background processes, and multiple clients can connect to the same Server at once.
- **Report-based state detection**: Condr does not parse screen text. Agent states come strictly from what each CLI reports through the Program Status Protocol (OSC 7501), official lifecycle Hooks (OSC 777) or, in a Chat, its structured protocol.

## Entity hierarchy

Condr organizes resources in the following hierarchy:

```text
Device (computer or virtual machine, holds a unique Ed25519 key)
└── Server (the single background service condr server per machine, owns the runtime)
    └── Session (Workspace tree and layout snapshot maintained by the Server)
        ├── Workspace 1 (bound to a Root Directory, such as ~/code/my-app)
        │   ├── Tab 1 (terminal Panes and a Diff Pane)
        │   └── Tab 2 Preview (Preview Pane for viewing and editing files)
        │
        └── Workspace 2 (Managed Worktree, isolated Git Worktree checkout on its own branch)
            └── Tab 1
                └── Pane 1 (Agent working on another item)
```

| Entity | Responsibility and lifecycle |
| :--- | :--- |
| Device and Server | Each computer running Condr is a Device with a unique device key. One Server (`condr server`) runs per machine; closing a client does not stop the Server, unless the desktop app is [set to stop it on quit](/docs/start/install/#stop-on-quit). |
| Session | Layout structure maintained by the Server, including Workspaces, Tabs, Panes, and focus state. Changes are saved to the Session Snapshot and restored with Agent Conversation references after a Server restart. |
| Workspace | Project container anchored to a unique absolute Root Directory. Closing a Workspace stops its terminals without deleting files on disk or any Git Worktree. |
| Managed Worktree | Isolated Git Worktree created by Condr and associated with its parent repository, opened as its own Workspace. |
| Tab | Page container within a Workspace, numbered sequentially from `1` in its current order and optionally named. |
| Pane | Layout leaf within a Tab: a terminal Pane (powered by Ghostty's `libghostty-vt`), a Chat, or a viewer Pane (Diff Pane, Preview Pane, or Git Graph). |
| Chat | Conversation interface to one Agent, started by Condr through the CLI's structured protocol. The conversation stays in the CLI's own records and can move to a terminal and back. |
| Agent | Recognized command-line program running inside a terminal Pane or behind a Chat, reporting its own state. |
| Client | The desktop app (`condr-gui`), CLI (`condr`), or mobile app connecting to a Server. Clients do not own terminal processes. |

## Session Snapshot and restart recovery

A Session and an Agent Conversation live at separate layers:

- **Session**: the Workspace, Tab, and Pane structure maintained by the Server.
- **Agent Conversation**: the conversation history stored on disk by the native Agent CLI, identified by that CLI's session ID.

The Session Snapshot covers the following scope:

- **Saved**: the Workspace tree, Tab and Pane split layouts, working directories, and native session IDs of running Agents and Chats.
- **Not saved**: terminal scrollback history, process memory state, and Agent conversation contents (which remain owned by the native CLI).

After a Server restart, Condr rebuilds layouts and working directories, then runs the resume command for Agents that support conversation recovery. Chats load their conversations from the CLI's records.

## Managed Worktree

Multiple Agents editing the same directory can overwrite each other's changes. A Managed Worktree is an isolated Git Worktree checkout created by Condr, stored by default under `<repo>.worktrees/<branch>` beside the repository and listed as its own Workspace beneath the parent repository.

Before removing a Managed Worktree, the dialog lists the folder to delete, uncommitted or untracked changes, and the branch. Uncommitted changes are deleted only when confirmed, the branch is deleted only when checked, and any configured repository teardown runs first. See [Worktrees and run configurations](/docs/using/worktrees/).

## Clients and views

- **Independent views**: each client keeps its own record of the currently displayed Workspace and Tab, outside the Session and Session Snapshot. Multiple clients connected to the same Server switch views without affecting each other.
- **Simultaneous interaction**: every connected client can type, scroll, select text, and adjust layouts without locking other clients out.
- **Terminal sizing**: a terminal Pane shares one size across clients and adapts to the window that most recently took focus. Other windows align the terminal from the top-left corner until focused.

## Agent states

Agent states consist of Unknown, Idle, Working, Blocked, Done, Error, and Bell. For definitions and setup, see [Agent states](/docs/using/agents/#agent-states).

## Related documents

- [Workspaces, Tabs and Panes](/docs/using/workspaces/): Workspace creation, Tab and Pane layouts, and separate windows
- [Worktrees and run configurations](/docs/using/worktrees/): Managed Worktree creation, environment setup, removal, and Run Configurations
- [Chats](/docs/using/chats/): using an Agent through a conversation interface
- [Agent integrations](/docs/using/agents/): supported Agents, support levels, state sources, and Hooks
- [Changes and files](/docs/using/changes/): Diff Pane, Preview Pane, and Git Graph
- [Remote connections](/docs/using/remote/): SSH, Direct, and Peer-to-peer connection methods
