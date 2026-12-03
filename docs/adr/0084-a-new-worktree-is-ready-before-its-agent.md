# A New Worktree Is Ready Before Its Agent

Status: accepted 2026-12-01, after a review of Paseo, Superset, Conductor, Orca, T3 Code and herdr. Builds on ADR 0083, whose worktrees it makes ready; ADR 0059, whose typing at the prompt it reuses; and ADR 0068, whose Start it moves the commit point of. Amends AGENTS.md, whose database held Tasks alone.

A Managed Worktree is a checkout of committed files. `.env` and its like are not there and the dependencies are not installed, so an Agent started in one fails at once and the person prepares it by hand. Paseo, Conductor and Orca copy the ignored files a committed `.worktreeinclude` names; all five run a setup a repository declares, and named commands such as a dev server.

**`.worktreeinclude`.** The new worktree's own copy of the file, in `.gitignore`'s syntax, names paths of the repository's work tree to copy: only what git ignores there, so committed files are never overwritten, and a directory whole. A path the worktree already has is left alone, and so is one whose folder the worktree's checkout made a link, which would carry the copy out of it; a pipe, socket or device is refused rather than read. A path that fails to copy is said in the new Pane and, to the Client that asked, in one toast; the rest are still copied and the worktree opens. The copy happens before the Workspace opens, since the setup needs the files. An ignored directory nothing matches is not searched, so `node_modules` is never walked and a pattern for a path inside such a directory copies nothing.

**`condr.toml`.** At the repository's root, committed:

```toml
[worktree]
setup = "pnpm install"
teardown = "docker compose down"

[run]
dev = "pnpm dev"

[windows.worktree]   # on Windows, in place of its namesakes
setup = "pnpm install --frozen-lockfile"
```

A worktree reads its setup from its own checkout, the commit it started from, so a branch that changes its setup gets its own. Each command is written to a file in the Server's data directory and run with `/bin/sh <file>`, or on Windows with `pwsh`, else `powershell`, `-NoProfile -ExecutionPolicy Bypass -File`: neither the command's lines nor its quotes meet the person's shell, so a fish or PowerShell user's setup is the same `sh` script. The PowerShell file starts with a BOM, without which Windows PowerShell reads it in the ANSI code page and a Chinese path breaks it, and ends with `if (-not $?) { exit … }`, since `-File` exits 0 after a failing last command where `sh` exits with its code. Every Pane learns `CONDR_WORKSPACE_ROOT`, and a worktree's `CONDR_REPOSITORY_ROOT`, its repository's own root as git finds it, which a setup copies or links from, and which the teardown has too, though the Workspace the worktree came from be a folder inside it.

**Approval.** These are commands a repository wrote, so Condr runs one only once the person approved exactly it for this repository: the SHA-256 of the repository's path and the command's text, kept in a new `approvals` table of `server.sqlite`. The database's feature is `store` now that it holds more than Tasks. A worktree's setup, its teardown and each `[run]` command are approved on their own, so running a setup approves no teardown. `CreateWorktree` and a Task's Start say what an unapproved setup does: `ask` asks the Client that asked, with `WorktreeReady` listing the commands, and runs it on `WorktreeSetupAnswer { run: true }`, which approves it; `run` approves and runs it, and carries the setup the person was shown, so a file that says otherwise by now is skipped, with why in the Pane, as `RunCommand` refuses one; `run` without the text, the CLI's `--trust`, approves what the file says; `skip` leaves it. The GUI asks; closing the question without Run skips the setup. The CLI skips unless given `--trust`. An approved setup runs whatever the request says. There is no way to revoke an approval yet.

**Setup.** It runs only in a worktree Condr has just made, not in one opened or reopened. Once approved and the shell is at its prompt, the Server types its line into the new Workspace's first Pane, where its output stays, and learns its end and exit code from the shell's own marks (OSC 133;D), counted by the terminal. A shell that marks no command's end, cmd or one Condr does not know, keys the person typed first, or a prompt that does not come in 30 seconds leave the command printed in the Pane for the person to run. A failed setup removes nothing. A Pane with something to type or wait for polls its shell every 100 ms, as an idle Pane's slow probe would miss the prompt.

**The Agent waits for it.** `agent start` in a Pane whose setup is still to run answers `setup_running`, on which the CLI waits however long it takes, its own timeout starting after; a failed setup answers `setup_failed` once, so a later start goes ahead. A Task's Start in a new worktree commits as soon as the setup is queued, so neither a long nor a failed setup undoes the worktree, then waits for it, types the Agent after a success or a skip, and answers then, so the 30 seconds the card gives an Agent to appear start after the setup. `condr worktree create` says how the setup stands, `running`, `asking`, `skipped: …`; `WorktreeSetupStatus` asks the Server.

**Run Command.** The Workspace menu's Run Command… and the Command Palette's `run-command` open a dialog listing the `[run]` commands of the Workspace's `condr.toml`, read when it opens. Picking one asks first when its exact text is not approved, then runs it in a Tab named after it, typed at its shell's prompt like a setup, so Ctrl+C keeps the Tab and the shell runs it again. While that Tab is open, picking the command again shows it rather than starting a second server on the same port. `RunCommand` carries the text the person saw; a file that says otherwise by now is refused.

Declined: per-worktree port allocation and a reverse proxy, which Paseo and Conductor have and the others do not; supervising services; symlinked shared directories, as Orca's; running the setup beside the Agent, as Superset does by default, which leaves the Agent without its dependencies; reading the setup from the parent's working tree, which an uncommitted edit would change unseen; and a run-once approval. Not in this decision: teardown, which runs before a removal and belongs with it; revoking approvals; a setup status in `workspace get`, which would need the state in the Session's stream.

Tests: in `condr-core`, `condr.toml` with its Windows overrides and the approval keys; the include file copying what git ignores and it names, a directory whole, leaving what is there, not searching an ignored directory nothing matches, and nothing without the file; the Pane's roots in its environment. On the wire, every new message both ways. Against a real Server through the CLI: an unapproved setup skipped while the files come, a trusted one run with the repository's root in its environment before the Agent, an approval remembered, a failed setup keeping the worktree and refusing the Agent with `setup_failed`, and a `[run]` command refused until approved, then a Tab, shown again the next time. A Task started in a new worktree runs its setup before its Agent; a failed setup starts the Task without one. In the GUI, a new worktree's setup asks and runs on Run, and Run Command lists, asks and runs in a Tab.

> ADR 0086 reads the setup, the teardown, `.worktreeinclude` and `[run]` from the repository's Root on disk, not from the worktree's commit, and edits them in Settings > Repositories, whose Save approves them.

> ADR 0087 shows the include file and the setup in the New Worktree dialog, where ticking Run setup approves it; `ask`, `WorktreeSetupAnswer` and the question after Create go, and `if_approved` is the CLI's default.

> ADR 0088 replaces Run Command with IntelliJ IDEA's Run widget in the title bar and its Run Configurations dialog: a configuration's Tab runs it again once its command ended, one that allows multiple instances opens another Tab, and the Server tracks whether each runs from its shell's OSC 133 marks.
