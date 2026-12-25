---
title: Workspaces, Tabs and Panes
description: Workspace creation and status, Tab and Pane layouts, and separate windows
---

A Workspace is the basic project container in Condr, bound to a single project directory. Inside a Workspace, terminals, Agents, and viewers are organized across Tabs and Panes.

## Workspace creation

- **Interface entry**: click **New Workspace** in the sidebar and choose one of three options. The Start Page lists the same three entries:
  - **Open Project**: opens an existing folder, using the system folder picker locally or an absolute path on a remote Device.
  - **Clone Repository**: clones a Git repository after providing the repository URL, confirming the location and folder name, and clicking **Clone**. Condr creates the folder, opens the Workspace, and types `git clone` into its first terminal once the Shell is ready. Cloning runs with the target Device's own git, keys, and credentials; password or host-key prompts are answered directly in the terminal, and `Ctrl + C` cancels it.
  - **New Directory**: creates an empty folder on the target Device.
- **Command line**: run `condr workspace create --cwd ~/code/my-app` to open an existing directory, or `condr workspace clone <url> [<directory>]` to clone into a new directory.

## Workspace status and menu

Each Workspace row in the sidebar displays status information and provides context-menu actions:

- **Name**: displays the folder name by default; right-click and select **Rename** to change it.
- **Pin**: right-click and select **Pin** to keep the Workspace at the top of its Device's list with a pin mark; **Unpin** returns it to the top of the remaining Workspaces. Dragging a Workspace next to a pinned one also pins it.
- **Git status**: the second line displays the current branch and commits ahead of and behind upstream, such as `main ↑1 ↓2`. Outside a Git repository, it displays **no git**.
- **New Task**: right-click and select **New Task** to write a [Task](/docs/using/tasks/#task) for the Workspace.
- **Quick actions**: the context menu includes **Copy Path**, **Copy Branch Name**, **Open in New Window**, and **Close Workspace**, plus local-only file manager actions: **Open in Finder** on macOS, **Open in File Explorer** on Windows, and **Open in File Manager** on Linux or with a [file manager of your own](/docs/using/preferences/#file-manager).
- **Device folding**: clicking the arrow before a Device heading collapses its Workspaces. A collapsed Device shows Agent counts by state beside its name, remains collapsed after a restart, and highlights when the currently viewed Workspace is inside it.

For running multiple Agents in isolated Git Worktrees and branches, see [Worktrees and run configurations](/docs/using/worktrees/).

## Tabs

- **New**: click the **+** button (**New Tab**) on the Tab bar. Each new Tab inherits the current working directory. The **⌄** menu beside it opens a terminal, a [Chat](/docs/using/chats/) or a past conversation.
- **Rename**: right-click a Tab and select **Rename Tab**.
- **Reordering**: press and drag a Tab to change its order.
- **Numbering**: unnamed Tabs show a centered number starting from `1`; named Tabs show the number followed by the name. Numbers recalculate after reordering or closing. `Alt + 1` through `Alt + 9` (`Cmd + 1` through `Cmd + 9` on macOS) switch to the corresponding Tab number; `9` targets the ninth Tab and does nothing if fewer than nine Tabs are open.

## Pane layout

Pane title bar buttons and the top-right **⋮** menu (**Pane actions**) provide layout controls:

- **Split**: select **Split Right** or **Split Down**.
- **Zoom**: select **Toggle Zoom** to expand the active Pane across the content area; run it again to restore the layout.
- **Swap and dock**: drag a Pane's title bar onto the center of another Pane to swap positions, or onto an edge to split and dock on that side; **Swap** in the menu also swaps by direction. Dragging the divider between Panes adjusts their size.
- **Move to a new Tab**: drag a Pane's title bar onto the Tab bar, or select **Move to New Tab** from its menu.
- **Merging Tabs**: dragging a Tab onto a Pane of the active Tab places the entire Tab beside that Pane, splitting on the dropped edge. Dragging the active Tab onto an edge of its own Pane merges it with the adjacent Tab (the next Tab to the right, or else the one to the left) on the dropped side.

For terminal find, Shell Integration, image paste, file drop, and process termination rules, see [Terminal](/docs/using/terminal/).

## Viewer Panes

The [Diff Pane, Preview Pane, and Git Graph](/docs/using/changes/) are all Panes and follow the same layout rules:

- Each Workspace has at most one viewer Pane of each kind. Opening one for the first time creates a new Tab; selecting another file updates the same Pane in place regardless of which Tab holds it.
- Viewer Panes split, zoom, swap, and move like terminal Panes; dragging a viewer Tab onto a terminal Pane places it beside the Agent for side-by-side review.
- Splitting a viewer Pane opens a new terminal Pane in the Workspace's Root Directory.

## Separate windows

Devices, Workspaces, and Tabs can each open in their own window.

- **Detaching**: right-click the target and select **Open in New Window**, or drag it outside the window. When a window is maximized and has no outside area, use the context menu.
- **Single Pane limit**: a single Pane cannot move directly into a separate window. To view it separately, first move it via **Move to New Tab**.
- **Sidebar scope**: a Workspace window's sidebar lists only that Workspace; a Tab window has no sidebar.
- **Single display rule**: any item appears in only one window at a time. The original window shows a placeholder page with **Go to Window** and **Bring Back**.
- **Closing and restoration**: closing a separate window brings its content back to the main window; closing the main window quits Condr. Window positions restore after restarting Condr.
