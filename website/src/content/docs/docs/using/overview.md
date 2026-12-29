---
title: Interface overview
description: Areas of the Condr desktop interface, connection status display, and system notifications
---

The Condr desktop client handles rendering and interaction, while the background Server owns terminal processes, Agent states, and layouts. Closing a window does not stop background work. For command-line and scripted control of these features, see [CLI reference](/docs/reference/cli/).

![The Condr main window: the left sidebar lists Devices and Workspaces, terminal Panes fill the center, and the right sidebar shows the file tree](../../../../../../assets/screenshots/hero.png)

## Left sidebar

The left sidebar manages Devices, Workspaces, top-level navigation entries, and Agent states. Devices and Workspaces can be dragged to reorder.

- **Top entries**: **Search** (see [Search](/docs/reference/keybindings/#search)), **Tasks** (see [Tasks](/docs/using/tasks/)), **Experts** (see [Teams](/docs/using/teams/)), and **Forward Ports** (see [Port forwarding](/docs/using/remote/#port-forwarding)). Visibility toggles for each entry are in [Common settings](/docs/using/preferences/).
- **Needs you**: pinned at the top whenever an Agent needs confirmation, input, or has stopped with an error. Clicking a row jumps to that Pane.
- **Device list**: groups Workspaces by Device (the local machine displays as `Local`). Clicking a Device selects it; clicking a selected Device again collapses or expands its Workspaces, and hovering also reveals the collapse arrow. The context menu offers connect and disconnect, plus edit and delete for remote Devices. A disconnected remote Device remains disconnected on the next launch until reconnected manually.
- **Connection status icons**: the icon before each Device name distinguishes machine type (a monitor for the local Device, a server for remote Devices) and state. Green means connected; amber fading in and out means connecting; steady amber means the Server runs a different Condr version than this window; grey means not connected; a red fault server icon means the last connection failed. For version mismatches or failed connections, an amber triangle or red alert icon also appears at the right end of the heading: hovering displays the reason, and clicking dismisses the version notice or reconnects.
- **Workspace rows**: display the project icon, name, Git branch (**no git** outside a repository), and ahead/behind commit counts relative to upstream (`↑N ↓N`). Below each Workspace sit its Agents with live state badges (see [Agent states](/docs/using/agents/#agent-states)); right-clicking an Agent row opens its menu (see [Agents section](#agents-section)). Pinned Workspaces stay at the top of their Device's list with a pin mark and sync across all clients; newly pinned Workspaces appear after existing pinned ones, and dragging next to a pinned or unpinned Workspace pins or unpins it. For menus and layout controls, see [Workspaces, Tabs and Panes](/docs/using/workspaces/).
- **Bottom buttons**: **Keep the screen awake** (coffee cup icon), **Connect Remote Device** (SSH, Direct, and Peer-to-peer; see [Remote connections](/docs/using/remote/)), and **Settings** (gear icon, showing a red dot when an update is available).

### Agents section

The **Agents** section at the bottom of the left sidebar lists every Agent across all connected Devices and Workspaces:

- **Grouping and order**: grouped by Workspace and sorted by urgency by default (Blocked and Error first, followed by Bell, unseen Done, Working, and Idle; Workspaces with Agents needing attention rise to the top). Clicking **Group and Order** on the right of the heading switches to grouping by state or keeping sidebar order (which prevents rows from moving on state changes); Blocked and Error always remain first. When an Agent's state changes, its row moves to the new position, including the currently selected row.
- **Pinning**: right-clicking a row selects **Pin** or **Unpin**, placing pinned Agents into the **Pinned** group. This group sits after groups containing Blocked or Error Agents and before all others; when a pinned Agent is Blocked or Error itself, the entire group moves to the top, with only Blocked and Error promoted within the group. A pin stays attached to the Pane, so an Agent restarted in the same Pane remains pinned.
- **Row menu**: right-clicking an Agent, here or below its Workspace, also offers:
  - **Rename**: gives the Agent's Pane a name, which replaces its title in the sidebar, the Pane header, Search, notifications and on phones, and stays until the Pane closes. Saving an empty name brings the automatic title back.
  - **Mark as Unread**: shows a finished Agent as Done again after it was looked at, on every connected client, until its Pane is next opened. Available once the Agent has finished a turn; Codex needs 0.164 or later.
  - **Close**: closes the Agent's Pane, asking first while the Agent is running.
- **Row content**: each row displays the Agent's title, with its state on the right when Blocked, Error, Done, or Working (or its Workspace name when grouped by state or pinned). When the Agent reports a wait reason or error detail, it appears on the line below; clicking a row jumps to its Pane.
- **Sizing and folding**: dragging the divider above the heading adjusts the section height. Clicking the heading collapses the section to its header, showing Agent counts by state beside the title.
- **Cycling through Agents**: stepping through Agents in section order uses `Cmd + ]` and `Cmd + [` on macOS, and `Alt + ]` and `Alt + [` on Windows and Linux.

## Title bar

| Area | Description |
| :--- | :--- |
| Sidebar toggle | Collapses or expands the left sidebar; when collapsed, only Workspace initial icons remain. |
| Tab bar | Displays all Tabs in the current Workspace, numbered in order with shortcut access. Clicking **+** opens a new shell in the current Pane's directory. |
| Run configurations | Shown to the left of **Open in** when the repository's `condr.toml` defines Run Configurations, for picking, running, and stopping commands. See [Run configurations](/docs/using/worktrees/#run-configurations). |
| **Open in** | Opens the Workspace Root Directory in an external editor or file manager. Local Devices only; remembers the last choice per project. See [External editors](/docs/using/preferences/#external-editors). |
| Right sidebar header | Above the open right sidebar; shows the active view name (with count for Changes) and the **Refresh** button. |

## Panes

Terminal Panes and viewer Panes (Diff Pane, Preview Pane, Git Graph) are all Panes. They support splitting, zooming, swapping, docking, and resizing via dividers; see [Workspaces, Tabs and Panes](/docs/using/workspaces/).

- **Title bar buttons**: a terminal Pane title bar displays the Agent badge, terminal title, and buttons to split right, split down, and zoom or restore. Narrow Panes hide these buttons to preserve space for the title. Diff Pane, Preview Pane, and Git Graph reserve their title bars for view-specific buttons; split and zoom use the **⋮** menu.
- **⋮ menu**: provides Find, split, swap, zoom, Move to New Tab, and close actions.
- **Progress bar**: when a program reports progress (OSC 9;4 or a percentage in OSC 7501), a thin line appears along the top of the terminal using the terminal Color Scheme: blue during normal progress, red on failure, yellow when paused or waiting for input, and sweeping back and forth when indeterminate.
- **Program notifications**: when a program requests a desktop notification (OSC 9 or OSC 777) in a Pane that is not in view, Condr sends a system notification, except for Agents whose state notifications Condr already handles.

## Right sidebar

The column of icons along the right edge switches between the three views below; clicking the active icon again closes the sidebar. The active view and open state persist per Workspace. See [Changes and files](/docs/using/changes/).

- **Files**: browses the project directory tree. Directories containing changes carry a dot, and entries ignored by `.gitignore` appear dimmed. Clicking a file opens it in the Preview Pane; the context menu copies paths, inserts paths into the terminal, opens in an external editor, reveals in the file manager, creates, renames, deletes, uploads, and downloads files.
- **Changes**: active in Git repositories only, grouping modified files with added and removed line counts under **Conflicts**, **Tracked**, and **Untracked**. Clicking a file opens it in the Diff Pane.
- **Git History**: lists commits on the current branch, newest first. Clicking a commit lists its changed files, and clicking a file opens its diff in the Diff Pane. The header opens **Git Graph**.

## Start Page

When a Device is connected and has no open Workspaces, the window displays the Start Page with **Open Project**, **Clone Repository**, **New Directory**, and **Connect Remote Device**, plus a link at the bottom to reopen **First-run setup**.

## Connection status

- **Reconnecting overlay**: when an automatic reconnect lasts more than 2 seconds, a translucent overlay covers open Panes and displays the current connection step.
- **Connection page**: when reconnection fails or the Device has no open Workspaces, a dedicated connection page displays troubleshooting advice, the raw error message, **Copy error**, and **Connect**.
- **Background persistence**: the Server continues running while disconnected, and the window resynchronizes state and terminal output once the connection returns.

## System notifications

When Condr is in the background or the target Pane is not in view, system notifications fire in the following situations; clicking a notification jumps to the corresponding Pane:

- **Agent state changes**: an Agent finishes work, fails, or enters Blocked waiting for input.
- **Long command completion**: [Shell integration](/docs/using/terminal/#shell-integration) detects that a command running for more than 10 seconds has finished.
- **Program-requested notifications**: a terminal program requests a desktop notification through OSC 9 or OSC 777.
