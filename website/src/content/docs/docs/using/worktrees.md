---
title: Worktrees and run configurations
description: Managed Worktree creation, environment setup, and removal, Run Configurations, and condr.toml format
---

Multiple Agents modifying files in the same directory can overwrite each other's changes. A Git Worktree creates an additional checkout of the same repository on its own branch, allowing each Agent to work independently while leaving the original repository directory untouched.

## Creation

Right-click a repository's Workspace in the sidebar and select **Create Worktree**, or right-click a branch in [Git Graph](/docs/using/changes/#git-graph) and select **New Worktree from '…'**.

- **From**: the starting branch for the new Worktree. Defaults to the repository's current branch; other local branches or remote branches such as `origin/main` can be selected instead. Branches already checked out in another Worktree show that folder beside them.
- **New branch**: creates a new branch from the starting branch when a name is entered. Unchecking this option checks out the starting branch itself, provided no other folder has it checked out. Checking out a remote branch directly creates a local branch tracking it.
- **Remote branch fetching**: while the dialog is open, Condr runs `git fetch` in the background on the Device holding the repository, using the user's own keys, credentials, and proxy settings on that Device. If fetching fails, the reason appears beneath **From** and remote branches remain as last fetched.
- **Name**: the Worktree's folder name. Defaults to the branch name with `/` replaced by `-`, and can be edited manually.
- **Location**: the parent directory for the Worktree. Defaults to `<repository>.worktrees` beside the repository and can be configured via `worktree_root` in the Server configuration. Condr remembers the last location chosen for each repository.
- **Opens as**: a terminal or a [Chat](/docs/using/chats/). Starts on what **New tab opens** is set to. With **Setup** to run, the Chat opens once it has succeeded.

Clicking **Create and Open Worktree** opens the new Worktree as its own Workspace beneath the parent repository.

## Environment setup

A new Worktree contains only committed files. Right-click the repository's Workspace or any of its Worktrees and select **Open Settings**, or go to **Settings › Workspaces**, to configure preparation for new Worktrees.

- **Files to copy into new worktrees**: specifies ignored files to copy from the repository directory, saved as `.worktreeinclude`. Only files ignored by Git are copied; directories are copied whole; files already present in the Worktree remain untouched. Ignored directories not matched by any pattern are not searched inside: for example, when `build/` is ignored and the only pattern is `build/keep.txt`, that file is not copied.
- **Setup and Teardown**: **Setup** runs in the new Worktree's first terminal (keeping its output there); **Teardown** runs before removing a Worktree. Both are stored in `condr.toml` at the repository root.
- **Command approval**: the collapsed **Copy local project setup** section at the bottom of the Create Worktree dialog lists **Copy files listed in .worktreeinclude** and **Run setup** along with the full setup command:
  - Previously approved setup commands are checked by default; saving them in Settings approves them.
  - When setup changes outside Settings (such as after pulling changes), **Run setup** defaults to unchecked; checking it approves the displayed command.
  - Teardown is approved separately when shown in the Remove Worktree dialog.
  - If the file changes again after the dialog opens, setup is skipped and removal is refused.
- **Order relative to Agent startup**: an Agent started inside the Worktree waits for Setup to finish. If Setup fails, the Agent does not start and the Worktree remains open for inspection.

:::note
Condr uses [Shell integration](/docs/using/terminal/#shell-integration) to detect when Setup finishes. When Shell Integration is disabled or the Shell is unsupported, Setup does not run automatically and the terminal displays the command to run manually.
:::

## Change comparison

The **Changes** view compares a Worktree against its Base Branch and shows how many commits each side has ahead of the other, such as `3 ahead · 12 behind`. When behind the Base Branch, the Agent can be instructed to merge the Base Branch in.

## Opening existing worktrees

Right-click a repository's Workspace and select **Open Existing Worktree** to list other checkouts of the repository, including directories created with `git worktree add`. Click **Browse…** to select any folder. Condr does not remove Worktrees that it did not create.

## Removal

Right-click a Managed Worktree's Workspace and select **Remove Worktree**.

- **Dialog contents**: lists the folder to delete, files with uncommitted or untracked changes, and the branch; when **Delete the branch** is unchecked, the branch is kept. Choosing **Remove anyway** discards the listed uncommitted or untracked changes.
- **Branch handling**: checking **Delete the branch** removes the branch as well. It is checked by default when the branch contains no commits absent from the Base Branch; branches that cannot be deleted are kept with a message explaining why.
- **Teardown failure**: the repository's Teardown runs first. If it fails, the Worktree stays on disk and the dialog offers **Remove without the teardown**.

## Run configurations

Frequently used repository commands (such as a development server) are managed through the Run Configurations widget to the left of **Open in** in the title bar. A Worktree runs its parent repository's configurations.

- **Selection and execution**: choose a configuration from the list and click `▶` to run it in a Tab named after the configuration. The first run requires approval, and the button spins until the command starts.
- **Rerunning and stopping**: while running, click `⟳` to rerun and `■` to send `Ctrl + C`; clicking `■` again closes the Tab. When several configurations run at once, `■` displays the active count and opens a menu to stop individual runs or choose **Stop All**.
- **Multiple instances**: running an already active configuration prompts to **Stop and Rerun** (with a **Do not ask again** checkbox). Enabling **Allow multiple instances** opens an additional Tab to run in parallel instead.
- **Editing**: add or modify configurations via **Edit Configurations** at the bottom of the dropdown, **Run** and **Edit run configurations** in **Search**, or **Settings › Workspaces**.

:::note
Running-state detection relies on [Shell integration](/docs/using/terminal/#shell-integration). In a Shell without Shell Integration, the widget switches to the Tab without tracking process state.
:::

## condr.toml

Both `condr.toml` and `.worktreeinclude` live at the repository root. Condr reads their current working-tree contents directly, so edits apply to the next Worktree without committing; committing both files shares them with a team.

```toml
[worktree]
setup = "pnpm install"
teardown = "pnpm clean"

[run]
dev = "pnpm dev"
worker = { command = "pnpm worker", parallel = true }

[windows.worktree]   # replaces matching [worktree] entries on Windows
setup = "pnpm install"

[windows.run]        # replaces matching [run] entries on Windows
dev = "pnpm dev"
```

- **Execution environment**: commands in `condr.toml` execute under `sh` on macOS and Linux, and under PowerShell on Windows, independent of the configured default Shell.
- **`[run]` syntax**: standard entries use `name = "command"`; entries allowing parallel runs use `name = { command = "command", parallel = true }`.
- **`.worktreeinclude` syntax**: one pattern per line using `.gitignore` syntax, such as `.env*` or `node_modules/`.

## Command line

```bash
condr worktree create fix-login --from origin/main --trust --agent claude --prompt "Fix the login redirect"
```

This command creates the Worktree, runs its Setup, starts the Agent inside it, and sends the initial prompt. Without `--trust`, an unapproved Setup is skipped. Other operations use `condr worktree list`, `condr worktree open`, and `condr worktree remove`; see [CLI reference](/docs/reference/cli/#worktree).
