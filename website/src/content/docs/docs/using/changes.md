---
title: Changes and files
description: Git change review, Diff Pane, Git History and Git Graph, file preview and editing, and file upload and download
---

Condr provides built-in **Changes**, **Git History** and **Files** views in the right sidebar alongside the Diff Pane, Preview Pane and Git Graph, allowing code review, commit inspection, file editing and file transfers between local and remote Devices without leaving the window.

## Changes view

Toggle the right sidebar with the shortcut (`Cmd + Option + B` on macOS, `Ctrl + Alt + B` on Windows and Linux), or click **Changes** in the column of buttons along the right edge of the window; click it again to collapse the right sidebar.

The **Changes** view sorts modified files into three groups by Git status:

- **Conflicts**: Files with merge conflicts.
- **Tracked**: Files tracked by Git that have been modified.
- **Untracked**: Newly created files not yet tracked by Git.

Each file displays added and deleted line counts. The summary row above the list totals the file count and changed lines, with three actions at its right end:

- **Locate in Files** (crosshair icon): Switches to the **Files** view, expands every folder above the file currently shown in the Diff Pane, and selects and scrolls that row into view; the selection remains until another row in **Files** is clicked.
- **Expand All**: Expands every group and folder.
- **Collapse All**: Collapses every folder while keeping the top level of each group visible.

The list follows disk changes automatically. When changes fall behind (for example, on a network drive), click **Refresh** at the top right of the right sidebar so the Device rescans the Workspace, refreshing **Files** and the open diff as well.

## Comparison target

The button above the list shows the current comparison target (for example, **Against main**). Click it to switch between:

- **HEAD**: Lists only uncommitted changes; once an Agent commits, those files leave the list.
- **Base Branch**: The menu shows the branch name (for example, `main`). The list includes every change on the current branch since its merge base, committed or not, excluding commits added later to the Base Branch.

When Condr creates a Worktree with a new branch, the chosen **From** branch (including a remote branch such as `origin/main`, or the parent Workspace's branch at that time if unchanged) is recorded as its Base Branch. Beside the button, Condr shows commit divergence (for example, `3 ahead · 12 behind`); when behind, an Agent can merge the Base Branch in. Other Workspaces fall back to the default remote branch (such as `origin/main`), then local `main`, then `master`. When the current branch is the Base Branch itself or its upstream, only `HEAD` is available.

Each Workspace remembers its own comparison choice.

## Diff Pane

- **Opening and layout**: Clicking any file in **Changes** opens the Diff Pane. On first open it occupies a Tab of its own; drag that Tab onto a terminal to review side by side (see [Workspaces, Tabs and Panes](/docs/using/workspaces/)).
- **Diff display**: Highlights changes against the selected comparison target, with the target named in the title bar (for example, `Against main`). Long unchanged sections are folded; clicking a fold expands more lines above, below or in full.
- **View mode**: The title bar offers **Split** (two-column icon, old and new files side by side) and **Unified** (two-row icon, combined into one column). This choice applies to every Diff Pane and is persisted.
- **Jumping to the file**: Clicking **Show File** in the title bar opens the file in the Preview Pane at the line last clicked in the diff.

:::note
Detailed diffs are not shown for binary files or single files larger than 1 MiB.
:::

## Git History

Click **Git History** in the column of buttons along the right edge of the window to browse commits on the current branch. Commits appear newest first, with children always above their parents.

- **Branch status**: The top row displays the current branch name; when an upstream exists, it also shows commits ahead (`↑2`) and behind (`↓1`) as of the last fetch.
- **Commit list**: Each row displays the commit subject, short ID, author and date. New commits made by an Agent appear at the top automatically. Click **Show more** at the bottom of the list to load 100 more commits.
- **Changed files**: Clicking a commit lists its changed files with added and deleted line counts in a resizable pane below the commits; clicking the commit again hides it. The header row above the files also provides **Locate in Files**, **Expand All** and **Collapse All**. Clicking a file opens that commit's changes in the Diff Pane; the commit subject appears below the title bar, with an arrow to expand the full commit message.
- **Copying and context menu**: **Copy Commit ID** is available in the Diff Pane title bar and the commit context menu; the commit context menu also offers **Copy Subject**. Right-clicking a file opens its diff, opens its current version in the Preview Pane, locates it via **Locate in Files** or copies its path; files deleted by that commit cannot be opened or located.

**Git History** is read-only and does not check out, revert or create commits. Clicking a file in **Changes** returns the Diff Pane to the changes in the **Changes** view.

## Git Graph

Click the graph button in the **Git History** title bar, or select **Open Git Graph** in Search, to open Git Graph, displaying commits across all branches and tags in a layout matching IntelliJ IDEA's Git log.

- **Left branch tree**: Lists `HEAD`, local branches, remote branches (grouped per remote) and tags. Slash-separated names (such as `feat/search`) are grouped into folders, expanding only the path to the current branch by default. A filter field at the top narrows branches; double-clicking a branch filters to that branch; the context menu offers filtering, copying the branch name, and creating a new Worktree from that branch (see [Worktrees and run configurations](/docs/using/worktrees/)).
- **Middle commit list**: Draws the branch and merge graph alongside refs, author, date and short ID; merge commits appear in grey, and scrolling down loads more commits automatically. The filter bar above contains:
  - **Text or hash**: Press `Enter` to keep only commits whose message contains the text or whose ID starts with a hash of at least 7 characters.
  - **Branch**: Defaults to `HEAD` (the current branch, updating on branch switches). Select **All**, `HEAD` or any branch or tag from the menu, or click the clear button to show every branch.
  - **User**: Filters to a single author, either the current user (**me**) or any author in the loaded commits.
  - **Date**: Filters to **Last 24 hours**, **Last 7 days**, or a custom range picked via **Select** in the calendar.
  - **Refresh**: The rightmost button reloads commits and branches.
- **Right commit details**: Lists the selected commit's changed files at the top (with **Locate in Files**, **Expand All** and **Collapse All**), followed by the commit message, author and time, committer (when different from the author), refs, and every branch containing that commit. Double-clicking a file opens its diff in the Diff Pane; the context menu matches **Git History**.

Git Graph keyboard shortcuts (the commit context menu also offers copying the ID or subject and jumping to parent or child commits):

| Target | macOS | Windows / Linux |
| --- | --- | --- |
| Previous / next commit | `↑` / `↓` | `↑` / `↓` |
| Parent / child commit | `→` / `←` | `→` / `←` |
| Text filter (focus) | `Cmd + L` | `Ctrl + L` |
| Diff of the selected file (open) | `Cmd + D` | `Ctrl + D` |
| ID of the selected commit (copy) | `Cmd + C` | `Ctrl + C` |

Opening Git Graph collapses the right sidebar automatically. Git Graph reloads when `HEAD` or its upstream moves; click **Refresh** to pick up branches fetched or committed elsewhere. Git Graph is read-only.

## Multi-repository Workspaces

When a Workspace's Root Directory directly contains multiple Git repositories (for example, `api/` and `web/`), Condr displays each repository separately; if the Root Directory itself is also a repository, it appears alongside them.

- **Changes**: Inside **Conflicts**, **Tracked** and **Untracked**, each repository with changes appears as its own node showing its file count in that section and its branch; repositories without changes are omitted.
- **Git History and Git Graph**: Display one repository at a time, switched from the repository menu at the top of **Git History** or above the branch tree in **Git Graph**.
- **Files**: Dims ignored entries according to each repository's own ignore rules.
- **Sidebar status**: Shows the Root Directory's own branch when it is a repository, or the number of contained repositories otherwise. Repositories newly cloned into the Root Directory appear automatically.

Only repositories directly inside the Root Directory (including submodules) are detected, not deeper nested repositories. The Root Directory's own repository lists its changes normally while child repositories list their own. Only the Root Directory's own repository supports comparing against a Base Branch and creating Worktrees; when the Root Directory itself is not a repository, the Workspace compares only against `HEAD`. When the Root Directory is a subdirectory of a repository, **Changes** lists only changes within that subdirectory.

## Files view and Preview Pane

- **File tree**: Click **Files** in the column of buttons along the right edge of the window to browse the directory tree. Folders containing changes show a dot marker, and files ignored by `.gitignore` appear dimmed.
- **File preview**: Clicking any text file opens it in the Preview Pane. Syntax highlighting and scroll position refresh automatically when the file changes on disk.
- **Markdown, SVG and images**: Markdown and SVG files open rendered by default, with **Preview** and **Source** toggles in the Pane header. Common image formats (PNG, JPEG, GIF, WebP, BMP, ICO and TIFF under roughly 2 MiB) scale to fit the window, and animated images play automatically. Images in Markdown load only from local project files; remote images show their alt text instead.

## File editing

The **Source** view of the Preview Pane edits text files on both local and remote Devices:

- **Saving**: Press the save shortcut after editing (`Cmd + S` on macOS, `Ctrl + S` on Windows and Linux). A dot on the Tab indicates unsaved changes. Condr does not autosave; edits are written only on manual save to avoid overwriting Agent writes.
- **Changed line markers**: A bar beside the line numbers marks added (green) and modified (yellow) lines, and a red mark indicates deleted lines; matching markers appear on the scrollbar. Markers compare against the same target as **Changes** (`HEAD` or the Base Branch), update live as unsaved text changes, and appear only in Git projects.
- **Line ending preservation**: Files using Windows line endings (`CRLF`) preserve `CRLF` on added lines.
- **Disk conflicts**: If another program modifies a file while unsaved edits exist, the edited text stays intact and the header displays **Changed on disk**. Saving then asks whether to **Overwrite** or **Discard and Reload**.
- **Unsaved protection**: Condr prompts to save before switching files, closing the Pane or Tab, or quitting Condr. If another Device switches or closes the Pane, options remain to save, copy or discard the text.
- **Read-only and size limits**: Files that are not valid UTF-8 are shown read-only (with the reason in the header); binary files and text files larger than 1 MiB cannot be displayed or edited.

## File upload and download

Single-file upload and download are available on both local and remote Devices; folders are not supported.

- **Download**: Right-click a file in **Files** or **Changes**, or right-click the Preview Pane's Tab, choose **Download**, and select a save location. The completion notice offers to reveal the file in the system file manager. Deleted files cannot be downloaded, and **Git History** does not offer download.
- **Upload**: Drag files from the system file manager onto a folder, a file (uploads to that file's parent folder) or the empty area below the tree (uploads to the Root Directory) in **Files**; alternatively, right-click a folder or the empty area and choose **Upload Files** (multi-selection supported).
- **Name conflicts**: When files with the same name already exist, Condr asks once before uploading to **Replace** or **Skip** (**Skip All** for multiple files). Replacement cannot be undone.
- **Progress and concurrency**: The transfer strip at the bottom of the right sidebar displays transfer count and percentage; expanding it shows per-file progress with **Cancel**, and **Clear** dismisses finished items. Up to 4 transfers run concurrently per Device, with remaining files queued.
- **Disconnection and quitting**: Transfers fail if the connection drops and do not resume automatically; quitting Condr asks whether to cancel transfers in progress.
- **Command line**: Use `condr file download` and `condr file upload` from terminals or scripts (see [CLI reference](/docs/reference/cli/#file)).

## Context menu

Right-clicking a row in **Changes** or **Files** provides the following actions:

- **Locate in Files** (**Changes** only): Expands parent folders and selects the file in **Files**.
- **External editors**: Choose **Open in …** to open the file or project in an installed editor such as VS Code, Zed, Cursor or IntelliJ IDEA (see [Common settings](/docs/using/preferences/#external-editors)).
- **Insert Path into Terminal**: Pastes the full path of the file or folder into the most recently used terminal Pane, matching drag-and-drop onto a terminal Pane (see [File drop](/docs/using/terminal/#file-drop)).
- **Copy Relative Path** / **Copy Path**: Copies the relative or absolute path.
- **System file manager** (local Devices only): **Reveal in Finder** on macOS, **Reveal in File Explorer** on Windows, **Open Containing Folder** on Linux, and **Reveal in File Manager** with a [file manager of your own](/docs/using/preferences/#file-manager).
- **New File** / **New Folder** (**Files** only): Creates an entry inside a folder, beside a file or in the Root Directory from the empty area below the tree; a new file opens automatically in the Preview Pane.
- **Rename**: Renames a file or folder within its directory; existing names are refused.
- **Delete**: Permanently deletes a file or a folder with all its contents after confirmation, without using the system trash.

Condr never modifies anything inside `.git`.
