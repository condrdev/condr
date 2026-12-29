# The Phone Manages What Is a List

Status: accepted 2026-12-24. Amends ADR 0041, whose Companion changed nothing outside the terminal, and ADR 0059, whose Clone and New Directory were the desktop's alone.

People who use the Companion asked for Workspace management. The phone could answer an Agent but not give one new work: away from the desk there was no way to open a folder, make a worktree or start an Agent, and a finished Workspace stayed in the list until they were back.

**The boundary.** The phone adds, removes and changes what is a list: Workspaces, Managed Worktrees, terminals, and the Agent a new terminal starts. It does not touch what is a layout, the desktop's splits, drags, ratios and zoom, and it does not edit files. ADR 0024 stands: nothing is approved from a list or a notification; the reply is typed in the Pane.

**It lives on the Device's page.** The tabs stay Agents, Devices and Settings, and no page is added between a Device and its terminals. The page keeps listing terminals under their Workspace. "+" makes a Workspace; the Device's "…" gains Reorder; each Workspace's heading has a "…" with New Terminal, New Worktree, Rename, Pin, Close Workspace and, for a Managed Worktree, Remove Worktree, and a long press on the heading opens the same menu. A long press on a terminal, or the "…" over it, closes it. Order, pins and names are the Session's, so a change shows on every Client. A Workspaces tab was declined: managing Workspaces is a feature of the Device's page, not a place of its own.

**New Workspace is where and which Agent.** The ways are the desktop's: open a folder, clone, make a folder, and a worktree of a repository that is open. There is no prompt field: a first run in a folder often starts with the Agent asking whether to trust it, so the person has to be in the terminal anyway, and the field there takes the first message. The Agent last picked is offered again; "None" leaves a shell. Then the phone opens the new terminal. The desktop only gains a row: nothing is activated there.

- **A folder** is found one level at a time, from the home directory, with the folders that hold the open Workspaces as shortcuts, or by typing its path, without which another Windows drive could not be reached.
- **A clone** types `git clone` in the Workspace's first terminal (ADR 0059), so no Agent can start there and the form does not offer one.
- **A worktree** asks for the new branch, the branch to start from and whether to run the setup, shown as it is written. As on the desktop, running an unapproved setup approves it, and it starts unticked until then (ADR 0084). The Server's rule names the folder, and the include files are copied.

**Destructive actions say what goes.** Close Workspace always asks. Closing a terminal asks only when that stops an Agent. Remove Worktree lists the uncommitted files, the commits on no other branch, the Agents that stop and the teardown before one red button, and offers to go on without a teardown that failed (ADR 0085). The phone may force the removal: refusing it there would leave the person with a list they cannot act on. The desktop's unsaved Preview text is known only to its window, so closing its Workspace from the phone cannot warn about it.

**Nothing new in the protocol or the Server.** The phone sends the Calls the desktop sends. `condr-mobile`'s `companion/workspaces.rs` gives the apps two kinds of method. One waits for the Server's answer, off the main thread, and the form that asked stays open, with what was typed, until it worked. The other only sends, and a refusal is an error toast. The Session event that adds a Pane comes before the reply, so the terminal is known when the phone opens it. A connection that ends before the answer says so: the change may have happened, and the list shows it once the Device is back.

**The phone starts the Agent, the Server does not.** After the Workspace is made, the library sends `StartAgent` and does not wait for the Agent. A worktree whose setup runs refuses one until it is done, and a connection holds one Agent wait at a time, so the library asks again every half second. A phone that goes to the background before that starts nothing, and the person starts it from the terminal. Failures after the command was typed are not reported, since the terminal shows them.

**In demo mode** the forms open on a sample, and the last step says to pair a computer first.

**What others do.** Paseo makes a workspace, a worktree and an agent in one step with a prompt, and its users ask to browse for folders instead of searching for them. Orca has a sheet for the project, the start point and the agent; adding a project from the phone came months later, after repeated requests, which is why the first version here opens any folder. Orca's removal lists the files at risk and not the agents that stop. In Herdr's app, things made on the phone behave differently from the desktop's, which the shared Calls rule out here.

**Left for later:** writing and starting Tasks, reading a diff and sending a picture to an Agent, which are on the roadmap; swipes on a row; a Chinese interface; renaming a terminal, since the phone shows the program's own title; starting the Agent in the Server, with the Workspace, when people miss it after leaving during a setup.

Tests, with a real Server: a Workspace made in a new folder and refused a second time, renamed, pinned, moved, closed with its files kept; a terminal opened and closed; a refusal nobody waited for arriving as an error; a worktree made with its setup, its removal listing the file the setup left, a failed teardown skipped, and a connection that ends during a removal reported as such. In the apps, over the demo world: the page's actions, and a refused form that stays. By hand, on an iPhone simulator and an Android emulator with a real Server, light and dark: an opened folder, a new one and a worktree, each reaching its terminal, an Agent started in a new folder and after a setup, a dragged order, a removal forced past a failed teardown; and on the iPhone a clone, from a local path.

> ADR 0115: the phone's forms also ask whether the Agent opens as a Chat or in a terminal, a Chat at first. The reason above for having no prompt field, that a first run in a folder starts with a question about trust, is met in a Chat by the Chat asking it.

> ADR 0118: the phones show the name an Agent was given on a computer; they do not set it.
