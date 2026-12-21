---
title: Changes and file preview
description: Quickly see which files an Agent changed, compare code diffs (Diff) and preview project files in Condr.
---

When an Agent modifies or refactors your code, you need to quickly confirm which files changed and whether the changes are correct. Condr provides built-in views for file changes and previews and lets you make small edits to files directly, so you can review work without opening an external IDE.

## Open the changes panel (Changes)

- **Shortcut**: press `Cmd + Option + B` (macOS) or `Ctrl + Alt + B` (Windows/Linux).
- **From the interface**: click **Changes** in the column of buttons along the window's right edge; click it again to close the sidebar.

The Changes view sorts modified files into three groups by Git status:
- **Conflicts**: files with merge conflicts.
- **Tracked**: tracked files that have been modified.
- **Untracked**: files the Agent created that Git does not track yet.

Each file shows how many lines were added and deleted, and the row just above the list counts the files and sums their lines up. At its right end:

- **Locate in Files** (the crosshair) opens the file shown in the Diff Pane in **Files**: the sidebar switches to Files, the folders above the file open, and its row is selected and scrolled into view. It stays selected until you click a row in Files.
- **Expand All** opens every folder and group; **Collapse All** folds every folder, leaving each group's top level in view.

The list follows the disk on its own. If it ever falls behind, for example on a network drive, click **Refresh** at the top right of the sidebar to have the Device scan the Workspace again; it refreshes Files and the open diff too.

## Compare against HEAD or the base branch

The button above the list names what the changes are compared against, such as `Against main`, and its menu switches it:

- **HEAD**: only what is not committed yet. Once an Agent commits, those files drop off the list.
- **The base branch**: the menu shows the branch name, such as `main`. The list holds everything this branch changed since it forked, committed or not, and none of the commits the base branch gained since.

When Condr creates a Worktree with a new branch, it records the branch that branch started from as the base branch: the one chosen under **From**, a remote one such as `origin/main` included, which is the branch the parent Workspace was on unless you chose another. Beside the button, Changes shows how many commits each side has that the other lacks, for example `3 ahead · 12 behind`; when the branch is behind, ask the Agent to merge the base branch in. Other Workspaces use the remote's default branch (such as `origin/main`), then a local `main`, then `master`. When the current branch is the base branch itself or its upstream, only HEAD is available.

Each Workspace remembers its own choice.

## View code diffs (Diff)

1. Click any file in the **Changes** list, and the **Diff Pane** opens in the center area automatically. The first time it opens in a Tab of its own; drag that Tab onto your terminal to review side by side (see [Workspaces, Tabs and Panes](/docs/using/workspaces/)).
2. The page highlights exactly how the file differs from what you compare against, and the title bar names it, for example `Against main`.
3. **Split** (the two-column icon) shows the old and new file side by side; **Unified** (the two-row icon) shows them in one column. The choice in the title bar applies to every Diff Pane and is remembered.
4. Unchanged stretches are folded; click a fold to show more lines above or below it, or all of them.
5. Click **Show File** in the title bar to open the file in the Preview Pane at the line you last clicked in the diff.

> **Tip**: For very large binary files, or any single file over 1 MiB, the detailed comparison is hidden automatically to protect performance.

## Browse commit history (Git History)

Click **Git History** in the column of buttons along the window's right edge to see the commits of the Workspace's current branch, newest first, a commit always above the ones it came from:

- **The top row** names the branch and, when it has an upstream, how many commits it is ahead (`↑2`) and behind (`↓1`) as of the last fetch.
- **Each row** shows the commit's subject, short ID, author and age. When an Agent commits, the new commit appears at the top on its own.
- **Click a commit** to list the files it changed in a pane below the commits, with how many lines each added and deleted; drag the line between them to resize, and click the commit again to hide the pane. Click a file to open it in the Diff Pane as that commit changed it; the header shows the commit's subject, and the arrow next to it shows the rest of the message. The row above the files has **Locate in Files**, **Expand All** and **Collapse All**, as in Changes.
- **Copy the commit ID** from the Diff Pane header or a commit's right-click menu, which also copies its subject.
- **Right-click a file** to open its diff, open the file as it is now in the Preview Pane, find it in Files with **Locate in Files**, or copy its path. A file the commit deleted can't be opened or located.
- **Show more** at the end of the list loads the next 100 commits.

Git History only reads the repository: it does not check out, revert or create commits. Clicking a file in **Changes** returns the Diff Pane to the working tree.

## Every branch at once (Git Graph)

Click the graph button in Git History's header, or choose **Open Git Graph** in Search, to open **Git Graph**: the Workspace's commits on every branch and tag, laid out as IntelliJ IDEA's Git log lays them out.

- **Branches** on the left: `HEAD`, then Local, Remote with each remote, and Tags, with names like `feat/search` grouped into folders, folded but for the way to your current branch. Type in the field above to find one. Double-click a branch to show only its commits, or right-click it to do the same or copy its name.
- **Commits** in the middle, with the graph of how branches fork and merge drawn beside each subject, the branches and tags at each commit, the author, the date and the short ID. Merge commits are grey. Scroll down and the next commits load. Above them, as in IntelliJ IDEA:
  - **Text or hash**: press Enter to keep only the commits whose message holds the text, or whose ID starts with a hash of seven digits or more.
  - **Branch** starts at `HEAD`, your current branch, and follows it when you check out another. Pick All, `HEAD` or any branch or tag from its menu, or clear it to see every branch.
  - **User** keeps one author: you (**me**) or anyone in the commits loaded so far.
  - **Date** keeps the last 24 hours, the last 7 days, or the days you **Select** in a calendar.
  - **Refresh** at the far end reloads the commits and branches.
- **The selected commit** on the right: the files it changed, with **Locate in Files**, **Expand All** and **Collapse All** above them, then its message, its author and when, who committed it if someone else did, its branches and tags, and every branch it is on. Double-click a file to open it in the Diff Pane as that commit changed it; right-click it for the same menu as in Git History.
- **Keys**: Up and Down move through the commits, Right goes to the parent and Left to the child, `Cmd + L` (`Ctrl + L`) jumps to the text filter, and `Cmd + D` (`Ctrl + D`) opens the selected file's diff, and `Cmd + C` (`Ctrl + C`) copies the selected commit's ID. A commit's right-click menu copies its ID or subject and goes to its parent or child.

Opening Git Graph closes the right sidebar. It reloads when `HEAD` or its upstream moves; click **Refresh** to pick up a branch fetched or committed elsewhere. Like Git History, it only reads.

## Several repositories in one Workspace

When a Workspace's folder holds repositories directly inside it, such as `api/` and `web/`, Condr shows each of them, beside the folder's own repository if it is one:

- **Changes** lists every repository with changes as a row of its own inside the Conflicts, Tracked and Untracked groups, with how many files it holds there and its branch. A repository without changes is not listed.
- **Git History** and **Git Graph** show one repository at a time; the **Repository** menu in Git History's top row, and above Git Graph's branches, names each repository and switches between them.
- **Files** grays out what each repository ignores.
- The Workspace's row in the left sidebar shows the folder's own branch, or, when the folder is no repository, how many repositories it holds. A repository cloned into the folder appears on its own.

Only repositories directly inside the folder count, submodules included, not deeper ones. The folder's own repository lists its changes as before and leaves what lies in those repositories to them. Only the folder's own repository can compare against a base branch or create a Worktree; without one, the Workspace compares only against HEAD. When the folder is a subfolder of a repository, Changes lists only what lies inside it.

## Browse and preview project files (Files & Preview)

- **Switch to the file tree**: click **Files** in the column of buttons along the window's right edge to expand and browse project folders as you would in a file manager.
- **Change markers**: a folder with changes carries a dot, and files ignored by `.gitignore` are grayed out automatically.
- **Click to preview**: click any text file to open it in the **Preview Pane**. Syntax highlighting and scroll position refresh automatically when the file changes on disk.
- **Rendered Markdown and images**: Markdown and SVG files open rendered by default; switch between **Preview** and **Source** in the Pane's header. Images (PNG, JPEG, GIF, WebP, BMP, ICO and TIFF under roughly 2 MiB) scale automatically to fit, and animated images play automatically. Images in Markdown files are loaded locally from the project; web images display their alt text instead.

## Edit files (Preview)

The **Source** view of the Preview Pane is an editor, on local and remote Devices alike:

- **Edit and save**: type into the file, then press `Cmd + S` (macOS) or `Ctrl + S` (Windows/Linux). A dot on its Tab marks unsaved changes. Nothing is saved automatically, so your edits never race the Agent's.
- **Changed lines**: beside the line numbers, a bar marks each line added (green) or modified (yellow) and a red mark shows where lines were deleted; the scrollbar shows the same marks, so changes are easy to find in a long file. They compare with what **Changes** compares with (`HEAD` or the base branch), follow your unsaved edits as you type, and appear only in Git projects.
- **Line endings are kept**: a file that uses Windows line endings (`CRLF`) keeps them for the lines you add.
- **When the file changes on disk**: if the Agent writes the file while you have unsaved changes, your text stays as it is and the header says **Changed on disk**. Saving then asks whether to **Overwrite** the file with your text or to **Discard and Reload** it.
- **Unsaved changes are never dropped silently**: before you switch to another file, close the Pane or its Tab, or quit Condr, Condr asks whether to save. If another device switches or closes the Pane, you can still save your text, copy it or discard it.
- **Read-only files**: files that are not valid UTF-8 text, binary files and files over 1 MiB can be viewed but not edited; the header says why.

## Right-click menu

Right-click a file in the Changes or Files list to choose one of these common actions:

- **Locate in Files** (Changes only): select the file in the Files view, with the folders above it open.

- **Open in ...**: open the current file or project in a locally installed VS Code, Zed, Cursor or IntelliJ IDEA.
- **Insert Path into Terminal**: paste the file's or folder's full path into the most recently used terminal Pane, ready to pass to a command-line tool. Dragging the row onto a terminal Pane does the same (see [Drop files onto a Pane](/docs/using/workspaces/#drop-files-onto-a-pane)).
- **Copy Relative Path / Copy Path**: copy the file's relative or absolute path in one click.
- **Reveal in Finder / Reveal in File Explorer / Open Containing Folder**: show the file or folder in the system file manager (local Devices only).
- **New File / New Folder**: create an entry in the Files view: inside a folder, beside a file or at the project root from the empty area below the tree. A new file opens in the Preview Pane, ready to type.
- **Rename**: rename a file or folder within its folder. A name that is already taken is refused.
- **Delete**: delete a file or a folder with everything in it, after you confirm. Deletion is permanent and skips the system trash.

Condr never changes anything inside `.git`.
