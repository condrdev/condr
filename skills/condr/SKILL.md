---
name: condr
description: Operate Condr sessions through the condr CLI, including workspaces, tabs, terminal panes, and coding agents.
---

# Condr

Condr organizes Workspaces into Tabs and terminal Panes. Each Pane runs a shell, command, or agent CLI.

If a child shell resets PATH, invoke `"$CONDR_BIN_PATH"` instead of `condr` (PowerShell: `& $env:CONDR_BIN_PATH`). Panes inherit this absolute executable path from the Server.

Discover syntax with `condr --help`, `condr <group> --help`, or `condr <group> <command> --help`. Always include `--help` when exploring: `workspace create` alone creates a Workspace.

## Commands

All commands below start with `condr`.

| Command | Purpose |
| --- | --- |
| `workspace`, `tab` | `list`/`get` inspect; `create` opens a shell; `workspace clone <url> [dir]` makes the directory and types `git clone` into its first Pane once the shell is ready, then returns (read the Pane for the outcome); `focus` asks every GUI to show it; `rename` changes the label; `close` stops all contained terminals. |
| `worktree` | `create <branch> [--from <ref>] [--trust] [--agent <kind> [--prompt <text\|->]]` checks a branch out in a new Managed Worktree of the caller's repository (`--parent <id>` names another) and opens a Workspace on it, a remote `--from` such as `origin/main` fetched first; with `--agent` it starts that Agent there, named after the branch, and returns `.agent` beside `.workspace`, `.tab`, `.root_pane`, `.setup`. The repository's `condr.toml` setup runs first only when approved or given `--trust`; pass `--trust` only when the user asked for the setup to run. `list` shows the repository's worktrees and branches; `open <path>`; `remove <workspace id>` deletes the folder after the approved teardown and keeps the branch; it refuses uncommitted files unless `--force` (they are lost), and `--delete-branch`, `--trust`, `--skip-teardown` do what they say. Never force or delete a branch unless the user asked. |
| `pane list`, `pane get`, `pane current` | Inspect Panes or identify the caller. |
| `pane layout` | Inspect splits, dimensions, and neighbors. |
| `pane split` | Open a sibling shell right or down, inheriting cwd. |
| `pane focus`, `pane resize`, `pane swap`, `pane zoom` | Focus (by id also shows its Tab in every GUI), resize, exchange neighbors, or toggle full-Tab view. |
| `pane move` | Detach a Pane and reattach it beside another Pane (`--to <id> --side left\|right\|up\|down`); this is how the split tree is reshaped. |
| `pane close` | Stop and remove a Pane; the last Pane also closes its Tab. |
| `pane read` | Read recent terminal rows, including scrollback. |
| `pane send-text`, `pane send-keys`, `pane run` | Type without Enter, send keys, or submit a shell command. |
| `agent available` | Find supported agents on the Server's PATH. |
| `agent list` | List running agents and pending launches, with names, Pane IDs, and hook-reported native `session_id`. |
| `agent start` | Start a named agent in an idle shell and await readiness. Requires `--kind` and `--pane`; native arguments follow `--`. |
| `agent prompt` | Prompt an idle agent; `--wait` awaits its next settled state. |
| `agent wait` | Await a state without sending input. |
| `agent hooks` | `install`, `uninstall` or `status` the hooks that report an agent's state; states stay `unknown` until installed. |
| `task` | Written work an Agent starts on: `list`/`get` inspect (`get` adds the description); `create`/`edit` write one (`--description-file -` reads stdin); `start --kind <agent>` starts the Agent where the GUI would (or `--workspace <id>`, `--worktree [<branch>] [--from <ref>] [--trust]`, `--continue`; `--trust` as `worktree create`'s) and returns `.workspace`, `.tab`, `.pane`; `archive` closes the Workspace or removes the worktree only with `--close-workspace`/`--remove-worktree`; `restore`, `delete`. |
| `team` | Saved Teams of Roles, one the Leader: `list`, `get` (JSON with prompts), `set --file` (the same JSON), `delete`. `team start <team> ["<request>"]` starts a run in the calling Pane's Workspace: the Leader in a new Tab, which reads a Brief listing the Roles. In a run, `team member add <role> ["<assignment>"]` (Leader or non-Member) brings in `<role>-<n>`; `team send <to> "<text>"` (a Member, a Role, `leader`, `requester`) is typed into the recipient once it is at its prompt, arriving as `[team · from …]`; `team status`, `team log`, `team member remove`, `team stop [--close-members]`. In a Pane these mean its run; elsewhere add `--run` or `--workspace`. |
| `server start`, `server status`, `server run` | Start a background Server, check it (`status --json`: uptime, Workspace/Tab/Pane/Agent counts, clients, recent errors, autostart), or run it in the foreground. |
| `server autostart [on\|off]` | Start this machine's Server at login (at boot on Linux), or stop doing so; without `on`/`off`, show which. Only when the user asks. |
| `server stop`, `server restart` | Stop all terminals; restart restores layout/cwd and resumes saved native conversations in fresh shells. Run restart from outside Condr. |
| `server invite`, `server clients`, `server revoke` | Pair remote devices, list paired devices, or revoke access. |
| `device list` | List the remote Devices saved on this machine, whether each answers, and its Workspace count. |
| `--device <name> port forward <port>...` | Forward a Device's ports to this machine's loopback (`REMOTE` or `LOCAL:REMOTE`, `0:REMOTE` lets the system choose). Keeps running: start it in the background or another Pane; its first JSON line means the ports listen. |
| `--device <name> file download <path> [dest] --workspace <id>`, `file upload <file> <path> --workspace <id>` | Move one file between this machine and a Device's Workspace. Paths are Workspace-relative; an existing target needs `--replace`. |
| `--device <name>` (before any group) | Run the command on a saved Device instead of the local Server; `CONDR_DEVICE` sets the default. `workspace list --all-devices` lists every Device's Workspaces, each tagged `device`, plus `unreachable` Devices. |

## Targets and Results

- Inside Condr (`CONDR_ENV=1`), `CONDR_SOCKET_PATH` selects the Server; `CONDR_PANE_ID` identifies the caller. The command sandbox must permit access to this socket. Omitted optional Pane targets mean the caller; use explicit IDs for other Panes.
- Devices are the machines the GUI connected to and saved; names match the GUI sidebar. `--device` connects to that machine's Server for one command, so IDs and names in the result belong to that Device: pass the same `--device` to every follow-up (`workspace create`, `agent start`, `agent prompt`, `agent wait`, `pane read`). Without `--device`, results with no `device` field are local. Caller defaults (`CONDR_PANE_ID`) do not apply on another Device; give explicit targets. `server` and `agent hooks` act on this machine only and refuse `--device`; run them on that Device.
- Read IDs from responses: creation returns `.workspace`, `.tab`, and/or `.root_pane`; splitting returns `.pane.pane_id`. Each GUI shows what it chose; create/split leave every GUI where it is unless `--focus` is requested, which asks all of them to show the result. `tab create` without `--workspace` needs to run inside a Pane.
- Resume requires installed hooks and the native transcript on the Server. Hook reports save resume IDs; any observed process exit clears its ID. Server shutdown saves the existing IDs without an extra process check. Resume reopens the conversation without sending a prompt. Resume submits once; read any failure in the Pane and retry with the native resume command. OpenCode uses a TUI plugin installed with `agent hooks install opencode`; remove an old development `plugins/condr.js` before installing it.
- Agent targets are names assigned by `start` or numeric Pane IDs. Names match `[a-z][a-z0-9_-]{0,31}`, are unique, and last until exit or Server restart.
- Workspace/Tab/Pane/Agent/Task commands return JSON, except `pane read` returns text. Their failures emit `.error.code` and `.error.message` JSON to stderr, exiting 1; usage errors exit 2. Server administration uses text.
- `prompt --wait` and `wait` default to `idle`, `done`, `blocked` or `error`; `--until` selects states, `--timeout` is milliseconds. `done` is a finished turn, `error` a failed one, `blocked` needs input; `unknown` is not ready. Wait returns state; use `pane read` for output.
- A `blocked` agent's `detail` (also on `agent list` and `pane list`) says what it waits for when the agent told Condr: `Bash: cargo test` is a permission to approve in the Pane, a question text is a question to answer, `Login` is a sign-in. An `error` agent's `detail` says why it halted. `null` means look at the Pane.
- Goose and MiniMax Code are recognized only: `wait` and `prompt --wait` fail at once with `agent_reports_no_state`, though `agent list` shows the state Goose reports itself; prompt without `--wait` and follow it with `pane read`.
- Kimi Code's state comes only from its own reports: before 2.4 it reports none and stays `unknown`, so `wait` times out; use `pane read` there.
- Codex reports nothing until its first turn: `agent start --kind codex` returns `unknown` once the process is identified, and the first `agent prompt` is accepted in that state; check `pane read` first if a trust or hooks-review dialog might be showing.
- Blocked starts return `agent_not_ready` and retain the name. Timeouts leave processes running; startup timeouts release pending names. Inspect `agent list` and `pane read` before retrying; relay approvals or questions requiring the user's decision.
- In a worktree whose setup still runs, `agent start` waits for it however long; a failed setup is `setup_failed`, after which `pane read` shows why and a second `agent start` goes ahead.
- Parallel Agents each get a worktree of their own, never one shared folder: `condr worktree create <branch> --from origin/main --agent <kind> --prompt -` per Agent, then `agent wait <name>` with the name it returns. Their changes stay on their branches; merging them is the user's call.
- Task ids are UUIDs, always given in full; inside a Pane an omitted id is the Task holding its Workspace (`no_task` if none). Started on a Task, read the file the prompt names; `task get` reads the Task again. When the user asks for follow-up work to be recorded, `task create` it. Never `archive` or `delete` a Task unless asked: whether work is finished is the user's call.
