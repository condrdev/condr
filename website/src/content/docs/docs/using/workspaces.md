---
title: Workspaces, Tabs and Panes
description: Open projects, give Agents isolated branches with Git worktrees, and arrange your terminal layout.
---

A Workspace is the basic unit Condr uses to manage a project. Each Workspace maps to one project folder, where you can run several terminals or Agents in split Panes and multiple Tabs.

## Open a project (Workspace)

- **From the interface**: click **New Workspace** in the sidebar and choose one of three ways; the Welcome page lists the same three.
  - **Open Project**: an existing folder. Locally you pick it directly; on a remote server you enter its absolute path.
  - **Clone Repository**: paste the repository URL, check where it goes and what the folder is called, and click **Clone**. Condr makes the folder, opens the Workspace and types `git clone` into its first terminal once the shell is ready. The clone runs there with that machine's own git, keys and credentials, so you answer any password or host-key question in the terminal; press Ctrl+C to stop it.
  - **New Directory**: an empty folder, made on the machine the Workspace belongs to.
- **From the command line**: run `condr workspace create --cwd ~/code/my-app`, or `condr workspace clone <url> [<directory>]` to clone into a new folder.

### Read the project status

The project list in the sidebar shows each project's status directly:

- **Project name**: the folder name by default. Right-click → **Rename** to rename it.
- **Pin**: right-click → **Pin** keeps a project at the top of its device's list, marked with a pin; **Unpin** puts it back first among the rest. Dragging a project next to a pinned one pins it too.
- **Git status**: the second line shows the current branch and how many commits it is ahead of and behind its upstream, for example `main ↑1 ↓2`. Outside a Git repository it shows `no git`.
- **Quick actions**: right-click a project → **Copy Path**, **Copy Branch Name**, **Open in Finder** (File Explorer on Windows; only for a project on this machine) or **Open in New Window**.
- **Fold a device**: hover a device's heading and click the arrow before its name to hide its projects. A folded device counts its Agents by state beside its name, stays folded after a restart, and lights up while the project you are looking at is inside it.

## Give each Agent its own worktree

Agents working in one folder trip over each other's changes. A Git worktree is a second checkout of the same repository on a branch of its own, so each Agent can work in one while the repository's folder stays as it is.

- **Create**: right-click a repository's Workspace → **Create Worktree**, or right-click a branch in [Git Graph](/docs/using/changes/) → **New Worktree from '…'**. **From** is the branch to start from: the one the repository is on unless you pick another, local or remote such as `origin/main`; a branch another worktree has checked out shows that worktree's folder beside it. Type a name under **New branch** to start a new branch from it, or untick New branch to check out the From branch itself, which works when no other folder has it checked out. While the dialog is open, Condr runs your own `git fetch` in the background, with your keys, credentials and proxy, so remote branches are current; if it fails, the reason shows under From and the branches are as your last fetch left them. A remote branch checked out as it is becomes a local branch tracking it.
- **Where it goes**: **Name** is the worktree's folder, the branch with `/` as `-` until you type your own, and **Location** the folder it goes in: beside the repository, in `<repository>.worktrees`, unless `worktree_root` in the Server's configuration says otherwise; after that, wherever you last put one of the repository's worktrees. It opens as a Workspace of its own, listed under the repository's.
- **Review**: Changes compares the worktree with the branch it started from and shows how far the two have moved apart, for example `3 ahead · 12 behind`. When it is behind, ask the Agent to merge the base in.
- **Open an existing one**: right-click the repository's Workspace → **Open Existing Worktree** lists the repository's other checkouts, including ones made with `git worktree add`; **Browse…** picks any folder. Condr never removes a worktree it did not create.
- **Make it ready**: a new worktree has only committed files. Right-click the repository's Workspace, or one of its worktrees, → **Open Settings** to say what Condr does for each new one before its Agent starts. The same page is under **Settings → Workspaces**:
  - **Files to copy into new worktrees** lists ignored files to copy from the repository's folder, one pattern per line in `.gitignore`'s syntax, such as `.env*` or `node_modules/`. Only files git ignores are copied, a folder whole, and what the worktree already has stays. An ignored folder no pattern names is not searched, so `build/keep.txt` under an ignored `build/` copies nothing. It is saved as `.worktreeinclude`.
  - **Setup** runs in the new worktree's first terminal, its output staying there; **Teardown** runs before Condr removes a worktree. Both are saved in the repository's `condr.toml`, which also declares commands to run whenever you like, and can be written by hand:

    ```toml
    [worktree]
    setup = "pnpm install"

    [run]
    dev = "pnpm dev"

    [windows.worktree]   # on Windows, in place of the one above
    setup = "pnpm install"
    ```

    Condr reads both files from the repository's folder as they are, so a change applies to the next worktree without a commit; commit them to share them with your team. Commands run with `sh` (PowerShell on Windows), whatever your own shell. **Copy local project setup**, folded at the bottom of Create Worktree, shows what a new worktree gets: **Copy files listed in .worktreeinclude**, and **Run setup** with the whole setup it runs, ticked once you approved it. Saving them in Settings approves them; when the setup changes otherwise, say after a pull, Run setup starts unticked, and ticking it approves the setup shown. The teardown is approved on its own, when Remove Worktree shows it. If the file changes after the dialog showed it, the setup is skipped and the removal refused. An Agent started in the worktree waits for the setup, and does not start if it fails; the worktree stays for you to look at. Condr knows the setup ended through its [shell integration](/docs/using/preferences/#shell-integration): with it off, or in a shell it does not cover, the setup is not run and the terminal shows the command to run yourself.
- **Run configurations**: commands you run often, such as a dev server, sit in the title bar, left of **Open in**: pick one from the list, then **▶** runs it in a Tab named after it, after you approve it the first time, spinning until the command starts. While it runs, **⟳** runs it again and **■** stops it, with Ctrl+C; click ■ again and its Tab closes. Running it again while it runs asks to stop it first, unless you ticked **Allow multiple instances**, which opens another Tab. **Edit Configurations** at the bottom of the list, **Run** and **Edit run configurations** in Search, and the Workspaces page in Settings add and change them. They are saved in the repository's `condr.toml`, as `dev = "pnpm dev"` under `[run]`, or `dev = { command = "pnpm dev", parallel = true }` for several at once. A worktree runs its repository's. Whether one still runs comes from your shell's integration, so a shell without it only shows the Tab.
- **Remove**: right-click the worktree's Workspace → **Remove Worktree**. The dialog says what goes: the folder, any files with uncommitted or untracked changes, which are lost if you choose **Remove anyway**, and the branch, deleted when **Delete the branch** stays checked, which it is by default once the branch has nothing its base lacks; a branch that cannot be deleted stays, and a message says why. The repository's teardown runs first; if it fails, the worktree stays and Condr offers to remove it without the teardown.
- **From the command line**: `condr worktree create fix-login --from origin/main --trust --agent claude --prompt "Fix the login redirect"` makes a worktree, runs its setup and starts an Agent in it with that first prompt; without `--trust` a setup you have not approved is skipped; `condr worktree list`, `open` and `remove` do the rest. See the [CLI reference](/docs/reference/cli/#worktrees).

## Split and organize the terminal view

### Tabs

- **New**: click the **+** at the top to open a new Tab. Each Tab inherits the current working directory.
- **Organize**: right-click a Tab → **Rename Tab** to rename it, or press and hold a Tab to **drag it into a new order**.

### Split layout (Panes)

Click the menu in the top-right corner of a Pane:

- **Split**: choose **Split Right** (side by side) or **Split Down** (one above the other).
- **Zoom to focus (Zoom)**: choose **Toggle Zoom** to let the current Pane fill the whole window for a while, and choose it again to restore the layout (handy for reading long logs).
- **Rearrange**: press and hold a Pane's title bar and **drag** it to swap places with a neighboring Pane or regroup the layout.
- **Move to another Tab**: drag a Pane's title bar onto the Tab strip, or choose **Move to New Tab** in its menu, to give it a Tab of its own. Drag a Tab onto a Pane of the Tab you are looking at to put all of it beside that Pane; dropped on a Pane's edge it splits there. Drag the Tab you are looking at onto its own Pane's edge and it joins its neighbour, the Tab after it or else the one before, on that side.

### Diff, Preview and Git Graph are Panes too

The [Diff Pane, the Preview Pane and Git Graph](/docs/using/changes/) open in a Tab of their own the first time, and later clicks show the new file in the same Pane wherever it is. Drag that Tab onto your terminal to review a change beside the Agent that made it. They split, zoom and move like any Pane; splitting one starts a terminal in the project's root directory.

## Tips for working efficiently

### Find in the terminal

Press `Cmd + F` (`Ctrl + Shift + F` on Windows and Linux), or choose **Find** in the Pane's menu. A bar opens at the Pane's top right, and what you type is found in the Pane's whole history, including what scrolled off long ago:

- **Highlights**: every match sits on a slightly raised background, and the selected one is bold on the accent colour; both follow your colour scheme and light or dark mode. The bar counts the matches, `3/17` once one is selected, with a `+` while it is still searching.
- **Move between matches**: `Enter` goes to the previous match, up into the history; `Shift + Enter` comes back down. The view scrolls only when the match is off screen.
- **Close**: `Escape` or **×** ends the search and returns the keyboard to the terminal.
- **Matching**: plain text, without case for English letters. For regular expressions, read the history from the command line instead: `condr pane read <pane> --lines 5000 | grep -E '…'`.

The search belongs to the Pane, like its scroll position: another window showing the same Pane shows the same search, and moving between matches scrolls the Pane wherever it shows, the phone app included.

### Send a screenshot to a remote Agent

When you run an Agent on a remote server, copy a screenshot locally and press the same key you paste images into a local Agent with. It follows the computer you are on, not the remote Device:

- macOS / Linux: Ctrl+V
- Windows: Alt+V

Condr uploads the image to the server automatically and pastes its remote path into the command line, ready for the Agent to read.

### Drop files onto a Pane

Drag files from Finder or File Explorer onto a terminal Pane, and their paths are typed where the cursor is, quoted when they contain spaces, ready for the Agent or the command you are writing. A file or folder dragged from the **Files** list, or a file from the **Changes** list, goes in the same way, as its full path. The Pane outlines itself while you hover and takes the keyboard when you drop.

On a remote Device, the files are first uploaded into the project's `.condr/drops/` folder, and their paths there are typed once every file has arrived; progress shows at the bottom of the right sidebar. If the connection drops meanwhile, the transfer is aborted and nothing is typed. That folder keeps itself out of Git, a name already taken gets a number (`notes-2.txt`), and the files stay until you delete them. Folders cannot be dropped onto a remote Pane.

### Open links in the terminal

Hold the key and click a URL in the terminal to open it in your default browser:

- **macOS**: `Cmd + left click`
- **Windows / Linux**: `Ctrl + left click`

### Force text selection

While `vim` or another terminal program that captures the mouse is running, hold `Shift` and drag with the mouse to force a selection and copy the terminal text.

### Images in the terminal

Programs that draw with the kitty graphics protocol show their images right in the Pane: yazi's previews, `kitten icat`, viu, OpenCode's image preview, image.nvim, snacks.nvim, presenterm, timg and anything built on ratatui-image. Images scroll with the text, animations play, and they show on remote Devices and in the phone app too.

A few programs decide by environment variables alone and need to be told:

- **chafa**: `chafa -f kitty`
- **Codex**: draws no images in Condr yet; it only looks for kitty, Ghostty or WezTerm in its environment.

Sixel and iTerm2's image protocol are not supported. On Windows, programs run behind the system's console layer (ConPTY), which never passes the protocol's answers back, so most programs there decide images are unsupported and fall back to text.
