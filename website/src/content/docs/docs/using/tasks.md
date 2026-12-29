---
title: Tasks
description: Cross-Device Agent overview, standalone Tasks window, and creating, starting and archiving Tasks
---

Tasks mode brings every Agent on every connected Device into one view, organized in columns by state. Agents can be answered directly in this view, and written Tasks can be started with an Agent from the same place.

## Tasks mode

Click the **Tasks** row near the top of the sidebar (or the Tasks icon when the sidebar is collapsed) to open Tasks mode; the page occupies the main window's content area while the left sidebar stays visible. Click the **Tasks** row again to return to the previous Tab; selecting any Workspace or Agent in the sidebar switches to it directly. Tasks mode is available only in the main window; to keep it beside a Workspace, open it in a separate window.

Agents are arranged in five columns by state: **To do** (unstarted Tasks), **Needs you** (Bell, Blocked or Error), **Done** (finished and not yet viewed), **Working** and **Idle**. Cards cannot be dragged; they move automatically as Agents report state changes. Clicking a column heading collapses it to a narrow strip, and **Needs you** expands automatically when a new Agent enters it.

- **Board and Table**: Use the **Layout** menu on the right of the toolbar to switch between **Board** and **Table**. The Board displays full cards (Workspace, Device, branch, changes and what the Agent waits for), or one row per Agent with **Compact cards** enabled; the Table displays one row per Agent.
- **Scope filter**: Use the breadcrumb on the left of the toolbar (for example, `MacBook › api-server`) to narrow the view to one Device or one Workspace; selecting a repository includes its Worktrees.
- **Disconnected Devices**: Agent cards from disconnected Devices are hidden; the Device's status mark in the sidebar explains the reason.

### Terminal interaction

- **Opening and closing**: Clicking a card opens that Agent's terminal or Chat beside the cards (below the Board or to the right of the Table) and moves keyboard focus into the terminal. Shortcuts step to the next or previous Agent (`Cmd + ]` and `Cmd + [` on macOS, `Alt + ]` and `Alt + [` on Windows and Linux). Clicking the card again, clicking the close button above the terminal, or clicking the empty area of the cards closes the terminal.
- **Card preview**: Clicking the empty area of the cards returns keyboard focus to the cards. Arrow keys then preview each Agent without sending input or resizing its terminal; pressing `Enter` moves keyboard focus into the terminal.
- **Workspace view**: Clicking **Open in Workspace** leaves Tasks mode and opens that Agent's own Tab, where Panes can be split or rearranged. Layout and Tab shortcuts do not apply in Tasks mode.

### Separate window

On multi-monitor setups, Tasks and a Workspace can sit on separate screens. Clicking **Open in New Window** on the right of the title bar in Tasks mode moves Tasks into a standalone window and returns the main window to the previous Tab.

- **Interface and navigation**: Cards and terminals behave the same as in the main window, without a sidebar; the scope menu marks disconnected Devices. Items chosen through **Search** › **Go to** (including Agents) and **Open in Workspace** open in the main window.
- **Single terminal display**: A terminal is shown in one window at a time. When the main window displays the selected Agent's Tab, the Tasks window indicates this and offers **Go to Window**; once the main window switches away, the terminal returns to the Tasks window. Clicking a system notification still displays the Agent's terminal in the main window.
- **Returning and closing**: Clicking **Bring Back** on the right of the standalone window's title bar moves Tasks back to the main window. Closing the window hides it while keeping the selected card and any unsaved Task for the next time Tasks opens. Condr reopens the Tasks window in its previous position after a restart.

## Task

A Task records work before an Agent starts on it. Tasks are stored on each Device's Server, so every window and the `condr task` command access the same data.

- **Creation**: Click **New task** at the top of the **To do** column, or choose **New Task** in **Search** or in a Workspace's context menu in the sidebar. The context menu fills in that Workspace's Device and repository, and **Start** then defaults to that Workspace. Enter a title, a plain-text description, the target Device and an optional repository; nothing is written until **Save** is clicked.
- **Duplicating**: Open a Task in **To do** and click **Duplicate** to write a new one with the same title, description, Device and repository. Edit it and click **Save** to create it. To have two Agents work on the same thing, duplicate the Task before starting it.
- **Starting**: In the **Start** section on the right side of the form, choose where the Task runs: an **Existing Workspace**, a **New worktree** (with branch, folder and Setup configured as in [Worktrees and run configurations](/docs/using/worktrees/)), or, for a previously started Task, continuing in its last location. Select an Agent, choose **Terminal** or **Chat**, and click **Start …**; Condr opens the Workspace and starts the Agent. In a terminal the Agent is instructed to read the Task file (title and description) written by the Server; a [Chat](/docs/using/chats/) receives the title and description as its first message.
- **Running state**: Every Agent card in that Task's Workspace displays the Task's title, unless the Agent has been renamed. When no Agent remains running in the Workspace, the Task appears in the **Idle** column with "No agent running" and can be started again.
- **Archiving**: Click **Archive** when work is complete or dropped. Archiving a started Task asks whether to close its Workspace (which stops its Agents) and whether to remove its Worktree (the branch is always kept). A Worktree with uncommitted changes or a failing Teardown is kept, and Condr reports the reason. Archived Tasks appear under **Archived** at the bottom of **To do**, where **Restore** and **Delete** are available.

Each Workspace belongs to at most one Task at a time. Starting an Agent does not require Hooks; without Hooks, its Agent Conversation does not resume after a Server restart.

Command-line management is documented under [`condr task`](/docs/reference/cli/#task).
