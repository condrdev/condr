---
title: Core concepts
description: Learn Condr's entity hierarchy (Device, Server, Workspace, Tab, Pane, Agent) and its core design philosophy.
---

Condr is a unified workbench that is **terminal-centric and built for multi-Agent collaboration**. Unlike approaches that put the model in a Webview chat box, Condr runs each vendor's native Agent CLI in a real terminal environment, keeping the native experience while adding cross-device, multi-branch orchestration and state monitoring.

---

## Core design principles

- **Terminal first, native execution**: no rebuilt chat UI and no takeover of the conversation loop. Agents such as Claude Code and Codex run as native subprocesses in a PTY, keeping their context compaction, local configuration and tool ecosystem intact.
- **Runtime decoupled from view**: the server (`condr-server`) hosts the terminal processes, Agent states and layout snapshot, and is the single source of truth; a client window is only a projection of it. Closing a window does not affect background tasks, and several clients can connect at the same time without interfering with each other.
- **Deterministic state awareness**: no fragile regex scraping of screen text. Condr only relies on what the Agent itself reports: precise states and why it is waiting come over the terminal Program Status Protocol (OSC 7501) or through official lifecycle Hooks (OSC 777).

---

## Entity hierarchy

Condr's resources and interface are organized in a strict tree:

```text
Device (physical or virtual machine, holds a unique Ed25519 key)
└── Server (the single resident background service on the machine, owns the runtime)
    └── Session (the Workspace topology and split layout snapshot the server maintains)
        ├── Workspace 1 (main Workspace: bound to a root directory such as ~/code/my-app)
        │   ├── Tab 1 (split Panes running Agents or plain shells, and a Diff Pane beside them)
        │   └── Tab 2 Preview (a Preview Pane: browse and edit a file with syntax highlighting)
        │
        └── Workspace 2 (managed worktree: an isolated branch environment based on Git Worktree)
            └── Tab 1
                └── Pane 1 (an Agent running another task)
```

| Entity | Responsibility and lifecycle |
| :--- | :--- |
| **Device / Server** | The abstraction of a machine running Condr. Each device holds a unique cryptographic identity (Device Key); closing the client does not affect the Server. |
| **Session** | The layout topology the server maintains. Layout changes are written to the snapshot in real time, and after a Server restart the structure and Agent session contexts are restored automatically. |
| **Workspace** | A unit of project work, anchored to a unique absolute **root directory**. An isolated **Managed Worktree** Workspace can be derived from it using Git Worktree. |
| **Tab** | A page inside a Workspace that holds split Panes, switchable with the `1~9` shortcuts. |
| **Pane / Terminal** | A leaf of the layout: a terminal, on Ghostty's terminal core (`libghostty-vt`), or a viewer: the **Diff Pane** for reviewing a change, the **Preview Pane** that also edits the file, and **Git Graph**. Every Pane splits horizontally and vertically, zooms and moves; closing a terminal safely ends its whole process tree. |
| **Agent** | A recognized command-line program running inside a Pane. Its state is synced to the sidebar in real time, including the reason it is blocked. |

---

## Key mechanisms

### Session snapshot and restart recovery
Keep the **Condr Session** (the window and split topology the server maintains) apart from the **Agent Conversation** (the conversation context the Agent itself stores on disk):
- **What the snapshot records**: the Server continuously saves the Workspace tree, the split ratios of the Panes and the native session IDs of the running Agents.
- **Seamless continuation**: after a Server restart, Condr rebuilds the splits and restores the working directories; for Agents that support Hooks, it runs the resume command automatically to reconnect their context. *(Note: the terminal's past screen output and process memory state are not saved.)*

### Managed Worktree (isolated branches)
When several Agents change the same project at once, code and Git conflicts are almost inevitable:
- Condr can create a **Managed Worktree** for a repository, checking out a new branch in a separate `<repo>.worktrees/<branch>` directory and opening it as its own Workspace.
- Removing it says first what goes: the folder, and with it any uncommitted changes only when you choose to lose them, and the branch only when you ask. The repository's teardown runs before it.

### Independent Client views and multi-device collaboration
- **Independent views**: each connected Client keeps its own record of which Workspace and Tab it is viewing. When several devices connect to the same Server, switching views on one does not affect the others.
- **Simultaneous access**: every connected device can type, scroll, select and rearrange the layout without locking others out. A terminal keeps a single shared size and matches whichever window you last clicked into; other windows show the same terminal from its top-left corner until you click into them.

### Agent state indicators

| State | Meaning |
| :--- | :--- |
| **Working** | Running a task (thinking, generating text or calling tools). |
| **Blocked** | Waiting for your input or approval (listed in Needs you). |
| **Error** | The turn failed and the Agent halted (listed in Needs you with the reason). |
| **Done** | Finished in the background. Resets to Idle once focus returns to its Pane. |
| **Idle** | Idle: the turn is over and it waits for the next instruction. |
| **Unknown** | A plain shell session, or an Agent that has not reported. |
| **Bell** | The terminal rang its bell (Bell takes priority over the regular lifecycle states). |

---

## Quick links

- [Workspaces, Tabs and Panes](/docs/using/workspaces/): splitting Panes, shortcuts and using Managed Worktrees.
- [Agent integrations](/docs/using/agents/): the list of supported Agents and how state reporting is configured.
- [Changes and file preview](/docs/using/changes/): reviewing files with the Diff Pane and Preview Pane.
- [Remote connections](/docs/using/remote/): setting up SSH, Direct pairing on a LAN or direct P2P connections through NAT.
