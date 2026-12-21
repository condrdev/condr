---
title: Overview
description: The Condr interface layout, Agent state indicators, command-line operations and an index of the docs.
---

The Condr client renders the interface and handles interaction; terminal sessions, Agent processes and the window layout are all hosted by the background Server. Closing the window does not end running sessions.

![The Condr main window: the left sidebar lists Devices and Workspaces, terminal splits fill the middle, and the right sidebar shows the file tree](../../../../../../assets/screenshots/hero.png)

---

## Window layout

The Condr interface has four areas:

### Title bar

| Control / state | Description |
| :--- | :--- |
| **Sidebar toggle** | Collapses or expands the left sidebar. Collapsed, it keeps only the Workspace initial icons. |
| **Tab bar** | Shows every Tab in the current Workspace. Click `+` to start a new shell in the current Pane's directory. |
| **Open in** | Opens the project root in an external editor or file manager (local Devices only; remembers each project's choice). |
| **Right sidebar header** | Above the open right sidebar: the view's name, Changes with its count, and **Refresh**. |

---

### Left sidebar

Manages Devices, project Workspaces and Agent state. Drag Devices or Workspaces to reorder them.

* **Needs you**: the list of things waiting for you. It appears at the top when an Agent needs confirmation or input; click a row to jump to its Pane.
* **Devices and connections**:
  * **Device groups**: Workspaces are grouped by Device (the local one shows as `Local`). Click a Device to select it, and click the selected Device again to fold or unfold its Workspaces; hovering it shows the fold arrow too. The context menu connects and disconnects, and edits or deletes a remote Device; a remote Device you disconnect stays disconnected when Condr starts again, until you connect it.
  * **Status icon**: before each Device's name: a monitor for this machine, a server for any other. Green means connected; amber fading in and out, connecting; amber and steady, connected to a different Condr version than this window; grey, not connected; a red crashed server, the last connection failed. For a different version or a failed connection, a mark also appears at the heading's right end: an amber triangle or a red alert. Hover over it to read why; click it to dismiss the version notice or to reconnect.
  * **Connect Remote Device**: at the bottom; connects a remote Device over SSH, Direct or P2P.
* **Workspaces**:
  * Show the project icon, name and Git branch (`no git` outside a repository).
  * Status: when the branch is ahead of or behind upstream, the commit counts show as `↑N ↓N`.
  * Context menu: rename, pin, create a Git worktree or close the Workspace.
  * **Pin**: a pinned Workspace stays at the top of its Device's list, marked with a pin, on every computer connected to that Device. A newly pinned one goes after the others already pinned. Drag a Workspace next to a pinned one to pin it there, or next to an unpinned one to unpin it.
* **Agent rows**: every Agent listed under its Workspace, with a badge on its icon for its live state. Right-click one to pin it.
* **Agents**: a section at the bottom of the sidebar listing every Agent across all Workspaces and Devices, grouped under their Workspaces, the most urgent first (Blocked and Error, then a bell, then a Done you have not seen, then Working, then Idle); a Workspace with an Agent that needs you rises to the top. The button on the right of the heading groups them by state instead, and can keep them in the sidebar's order, so a state change moves nothing; Blocked and Error come first either way. A pinned Agent sits in the **Pinned** group, after any group with a Blocked or Error Agent and before the rest, or first when a pinned one is Blocked or Error itself; inside it, only Blocked and Error move up. The pin stays with the Agent's Pane, so an Agent you restart there is still pinned. Right-click a row to pin or unpin it. Each row shows the Agent's task, with its state on the right when it is Blocked, Error, Done or Working (its Workspace, when grouped by state or pinned), and below it what the Agent waits for, when it says. Click a row to jump to its Pane. A row moves the moment its Agent's state changes, the one you picked too, and slides to its new place. Drag the line above the heading to resize the section, and click the heading to fold it down to its heading, which then counts the Agents by state. `Cmd + ]` / `Cmd + [` (`Alt + ]` / `Alt + [` on Windows and Linux) step through it.
* **Utilities**:
  * Coffee cup at the bottom: keeps the screen awake with one click.
  * Gear at the bottom: Settings (a red dot appears when a new version is available).

---

### Main area (Tabs and Panes)

* **Terminal Tabs**: each Tab holds a set of split Panes. Tabs are numbered and a shortcut jumps straight to each.
* **Review Tabs (Diff / Preview)**:
  * Opened by clicking a file in the right sidebar, to compare changes or preview source.
  * Each Workspace has at most one of each, reused for the next file so Tabs do not pile up.
* **Pane controls**:
  * **Title bar**: shows the Agent mark, the terminal title, and the Split Right, Split Down and zoom / restore buttons, which step aside in a narrow Pane to leave the title room. A Diff, Preview or Git Graph Pane keeps its title bar for its own buttons; split and zoom it from its ⋮ menu.
  * **Progress bar**: a thin line along the top of the terminal shows a program's progress when it reports one (OSC 9;4, or a percentage in its OSC 7501 status), in the terminal colour scheme's blue: red when it failed, yellow while it is paused or waiting for you, and sweeping while it cannot tell how far it is.
  * **Program notifications**: a program that asks for a desktop notification (OSC 9 or OSC 777) gets a system notification while you look elsewhere, except an Agent Condr already notifies about.
  * **⋮ menu**: split, swap, zoom and close.
  * **Rearranging**: drag a Pane's title bar onto the center of another Pane to swap them, or onto an edge to split and dock there; drag the divider between Panes to resize them.

---

### Right sidebar

* **View buttons**: a column of buttons along the window's right edge opens **Files**, **Changes** or **Git History**; click the highlighted one to close the sidebar. Which view is shown, and whether the sidebar is open, is kept per Workspace.
* **Files (project tree)**: browse the project's directories. Folders with changes carry a dot, and files ignored through `.gitignore` are greyed out. Click a file to view it in the Preview Pane.
* **Changes**: active in Git repositories only. Lists changed files with added and removed lines, grouped as `Conflicts`, `Tracked` and `Untracked`. Click a file to review it in the Diff Pane.
* **Git History**: the commits of the current branch, newest first. Click one to list the files it changed, and a file to see its change in the Diff Pane. Its header opens **Git Graph**, a Pane with every branch's commits, their graph and filters.
* **Context menu**: copy the relative or absolute path, insert the path into the terminal, open the file in a local editor or reveal it in the file manager. It also creates, renames and deletes files and folders.

---

## Agent state indicators

Agent state shows in the **badges in the left sidebar**, the **Workspace counters**, the **Needs you** list and the **Agents** section.

| State | Meaning |
| :--- | :--- |
| **Working** | Running a task (thinking, generating text or calling tools). |
| **Blocked** | Waiting for your input or approval (listed in Needs you). |
| **Error** | The turn failed and the Agent halted (listed in Needs you with the reason). |
| **Done** | Finished in the background. Resets to Idle once focus returns to its Pane. |
| **Idle** | Idle: the turn is over and it waits for the next instruction. |
| **Unknown** | A plain shell session, or an Agent that has not reported. |
| **Bell** | The terminal rang its bell (Bell takes priority over the regular lifecycle states). |

> **Tip**: when an Agent in the background finishes, fails or becomes blocked, Condr sends a native system notification; clicking it goes straight to that Pane. To turn on state tracking, see [Agent integrations](/docs/using/agents/).

---

## Welcome page

Shown when a Device is connected but no Workspace is open yet, with **Open Project** and **Connect Remote Device** as shortcuts.

---

## Connection status

* **With no Workspace loaded**: the connection steps, troubleshooting advice and a retry button show in the centre.
* **With a Workspace loaded**: a status bar shows at the top of the Panes, hidden for the first 2 seconds of a reconnect.
* **While disconnected**: the Server keeps working in the background, and the window picks up its context and output once the network is back.

---

## Command line (CLI)

The `condr` command line exposes most of the window's features, for script automation and for Agents to call as a tool:

| Command group | Operates on |
| :--- | :--- |
| `condr workspace` | Workspace lifecycle: create, rename, focus, list or close. |
| `condr tab` | Tabs: create, rename, switch and close. |
| `condr pane` (layout) | Split, move, swap, resize and focus. |
| `condr pane` (I/O) | Send keys or commands, and capture and read a Pane's output. |
| `condr agent` | Find available Agents, install hooks, start an Agent in a Pane, send prompts and wait for the result. |
| `condr device` | List saved remote Devices and whether they are reachable. |
| `condr server` | Manage the local Server process (start, restart, pairing). |

### Scope rules
* **Inside a Pane's terminal**: bound to the current Workspace, Tab and Pane by default, with no context IDs needed.
* **In a system terminal**: connects straight to the local Server and needs the target IDs passed explicitly.
* **Remote operation**: add `--device <device name>` (host-level commands such as `server` and `agent hooks` run locally only).

---

## Suggested reading path

On first use, set up your workflow in this order:

1. **Environment and layout**: read [Workspaces, Tabs and Panes](/docs/using/workspaces/) to learn splits and isolated development with worktrees.
2. **Bring in Agents**: see [Agent integrations](/docs/using/agents/) and install hooks to turn on state sync.
3. **Files and code review**: see [Changes and file preview](/docs/using/changes/) for incremental review and diffs.
4. **Going further**:
   * For remote development, see [Remote connections](/docs/using/remote/) (SSH / Direct / P2P).
   * For multi-Agent collaboration, see [Agent automation](/docs/using/automation/).
   * For everyday shortcuts and external editors, see [Shortcuts and preferences](/docs/using/preferences/).
