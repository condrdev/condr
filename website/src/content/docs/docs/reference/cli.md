---
title: CLI reference
description: The syntax of the condr command line, its core workflows, the subcommand reference and its automation conventions.
---

`condr` is a high-performance terminal multiplexing control tool built for multi-device and AI Agent collaboration. It can be used in an interactive terminal, or as a headless script that drives back-end sessions.

Run `condr <group> <command> --help` to see each command's live help.

---

## Command format and syntax

```text
condr [--device <name>] <group> <command> [args...]
condr [options]
```

### Notation

* `<arg>`: a required argument.
* `[arg]`: an optional argument (inside a Condr Pane it usually inherits the current context).
* `a|b`: mutually exclusive options.
* `--`: everything after it is passed verbatim to the downstream process (such as the shell or Agent).

### Global options

| Option | Description |
| --- | --- |
| `--device <name>` | Targets a remote device (the name must match the sidebar configuration); may be placed before the group or at the end. Set a default with the `CONDR_DEVICE` environment variable. *Note: the `server` group, `agent hooks` and `agent skill` do not support this option.* |
| `--skill` | Prints the bundled Agent Skill description text (for injecting straight into an AI context) without connecting to the Server process. |
| `-V, --version` | Shows version information. |
| `-h, --help` | Shows the usage. Without a subcommand, returns the help (exit code `2`). |

---

## Context and execution environment

`condr` inherits context intelligently depending on the environment it runs in:

```text
[Current environment]
 ├── Inside a Condr Pane ──► reads the CONDR_SOCKET_PATH / CONDR_PANE_ID variables
 │                           Workspace, Tab and Pane arguments are omitted by default
 │
 ├── External terminal ────► connects straight to this machine's default Server socket
 │   (Bash/Zsh)               no current context, ids must be passed explicitly
 │
 └── With --device ────────► connects to the remote device's Server
                             local context is void, paths and ids must be passed explicitly
```

> **Tip**: if the Server is not yet running, most commands do not start it implicitly; they return the standard error `server_not_running` (exit code `1`).

---

## Quick Recipes

### Split a Pane and run a task

Split a new Pane to the right in the current Tab and run a build script in it:

```bash
# Split the Pane and capture the new Pane ID
NEW_PANE=$(condr pane split --direction right | jq -r '.pane.pane_id')

# Send the command and press Enter
condr pane run "$NEW_PANE" "cargo build --release"
```

### Remote Execution

Create a workspace on the remote device named `mac-mini` and view its terminal output:

```bash
# Create the workspace remotely
condr --device mac-mini workspace create --cwd "/home/dev/project" --label "Backend"

# Read the latest 50 lines of a remote Pane's terminal output
condr --device mac-mini pane read 3 --lines 50
```

### Agent automation

Start an autonomous Agent and wait for it to finish:

```bash
# Start a Claude Agent in a given Pane
condr agent start claude-agent --kind claude --pane 1

# Send a task prompt and wait until it is ready / awaiting confirmation (120 s timeout)
condr agent prompt claude-agent "Optimize the build configuration in the current directory" --wait --timeout 120000
```

---

## Command reference

### `server`

Manages the lifecycle, listening ports and device pairing of this machine's service. This group acts on the local machine only and does not support `--device`.

```bash
# Start the Server in the background; does nothing when it is already running
# --listen and --p2p are persisted to the configuration file
condr server start [--listen <IP:PORT>] [--p2p] [--snapshot <path>]

# Restart the Server, restoring the layout from the latest snapshot; never inside a Condr Pane
condr server restart [--listen <IP:PORT>] [--p2p] [--snapshot <path>]

# Stop the Server safely; exit code 0 even when it is not running
condr server stop

# Temporary foreground run for debugging; settings apply to this run only
condr server run [--listen <IP:PORT>] [--p2p] [--snapshot <path>] [--endpoint <path>]

# Show the running state, uptime, session counts, recent errors and Autostart; exit code 1 when not running
condr server status [--json]

# Start the Server when you log in (at boot on Linux), or stop doing so; without on/off, show which
condr server autostart [on|off] [--json]

# Install the current binary into the user's executable path and register PATH
condr server install [--start] [--restart] [--yes] [--json]

# Download the newest condr on the update channel, check it, and install it the way `install` does
condr server upgrade [--channel stable|nightly] [--force] [--restart] [--yes]

# Stop the Server and clean up the binary and PATH entry (user data and logs are kept)
condr server uninstall [--yes] [--json]

# Generate a one-time invite (valid for 10 minutes): prints its QR code (in a wide enough terminal), pairing code,
# Hosts (with Direct on) and Peer-to-peer link; needs a running Server with Direct or P2P enabled
condr server invite

# List the fingerprints and connection states of all authorized remote devices; needs a running Server
condr server clients

# Revoke a client's access and disconnect it immediately; a unique prefix is enough; needs a running Server
condr server revoke <fingerprint or prefix>

# Bridge stdio to the local socket; called automatically by SSH, no need to run by hand
condr server bridge [--endpoint <path>]
```

---

### `workspace`

```bash
# List all workspaces
# --all-devices aggregates every remote device in parallel; unreachable ones are listed under unreachable
condr workspace list [--all-devices]

# Create a workspace; --cwd defaults to the current directory (required with --device)
condr workspace create [--cwd <path>] [--label <name>] [--focus]

# Clone a repository into a new directory and open a workspace there; the directory
# defaults to the name git would pick, in the current directory (required with --device).
# Its first Pane types `git clone` once the shell shows its prompt; read that Pane for the outcome
condr workspace clone <url> [<directory>] [--label <name>] [--focus]

# Get the workspace's metadata and its Tab and Pane counts
condr workspace get <id>

# Focus every connected GUI window on the workspace
condr workspace focus <id>

# Rename the workspace
condr workspace rename <id> <new name>

# Close the workspace and terminate all of its terminal processes (files on disk are unaffected)
condr workspace close <id>
```

---

### `worktree`

```bash
# Check <branch> out in a new Managed Worktree of a repository Workspace and open a Workspace on it.
# --parent defaults to the calling Pane's Workspace, or the repository a worktree came from.
# A missing branch is made from --from (a local branch, or a remote one such as origin/main,
# fetched first with your own git fetch; a failed fetch is listed under .warnings), else from
# the remote branch of that name, which it tracks, else from the repository's HEAD.
# --agent starts that Agent in the new Workspace's first Pane, named after the branch, with
# --prompt as its first prompt (- reads stdin), after the setup the repository's condr.toml
# declares. --trust approves and runs that setup; without it an unapproved one is skipped.
# Returns .workspace, .tab, .root_pane, .setup (null without one; running, succeeded, failed …
# or skipped: …) and .agent
condr worktree create <branch> [--parent <id>] [--from <ref>] [--trust] [--agent <kind> [--prompt <text|->]] [--focus]

# The repository's linked worktrees, each with the Workspace open on it, and its local and
# remote branches as the last fetch left them
condr worktree list [--parent <id>]

# Open an existing linked worktree; Condr will not remove a worktree it did not create
condr worktree open <path> [--parent <id>] [--focus]

# Remove a Managed Worktree and close its Workspace, after the teardown its condr.toml declares,
# which runs only once approved (--trust approves it, --skip-teardown leaves it out). Uncommitted
# or untracked files refuse the removal unless --force, which loses them; the branch stays unless
# --delete-branch, and one that cannot be deleted stays with why under `notices`
condr worktree remove <workspace id> [--force] [--delete-branch] [--trust | --skip-teardown]
```

Give each Agent a worktree of its own: `condr worktree create fix-login --from origin/main --trust --agent claude --prompt "Fix the login redirect"`. A refused branch or start point is `rejected` with Git's reason. `agent start` in a worktree whose setup is still running waits for it; a failed setup is `setup_failed`.

---

### `tab`

```bash
# List Tabs, optionally filtered by Workspace
condr tab list [--workspace <id>]

# Create a Tab; the shell inherits the current Pane's directory by default
# --workspace is required outside Condr or when calling across machines
condr tab create [--workspace <id>] [--label <name>] [--focus]

# Query, switch focus or rename
condr tab get <id>
condr tab focus <id>
condr tab rename <id> <new name>

# Close the Tab; closing the last Tab closes its parent Workspace too
condr tab close <id>
```

---

### `pane`

*Note: when `[id]` is omitted, every command targets the Pane of the current context.*

#### Layout and management

```bash
# View all panes and their associated Agent states
condr pane list [--workspace <id>]

# Show the given pane, or the current pane
condr pane get <id>
condr pane current

# Split the pane and start the default shell in the same directory
condr pane split --direction right|down [--focus] [id]

# Focus the given Pane (and make every window show its Tab), or switch by relative direction
condr pane focus [--direction <left|right|up|down>] [id]

# Adjust an edge, by 0.05 by default
condr pane resize --direction <left|right|up|down> [--amount <ratio>] [id]

# Swap places with the adjacent pane in the given direction
condr pane swap --direction <left|right|up|down> [id]

# Re-anchor the pane's relative topology
condr pane move --to <target id> --side <left|right|up|down> [id]

# Maximize the current Pane or restore the split view
condr pane zoom [--on|--off] [id]

# Print the current Tab's split tree as JSON (including each pane's edges and neighbors)
condr pane layout [id]

# Terminate the pane's process and close it; closing the last Pane closes its Tab too
condr pane close <id>
```

#### Interaction and I/O automation

```bash
# Get the pane's terminal text (including scrollback, the last 80 lines by default)
condr pane read <id> [--lines <N>]

# Inject raw text into the terminal (without a carriage return)
condr pane send-text <id> <text>

# Send control keys or combinations: enter, esc, tab, ctrl+c, alt+shift+x, f1~f20
condr pane send-keys <id> <keys...>

# Shortcut: paste the command text into the terminal and immediately inject enter
condr pane run <id> <command>
```

---

### `agent`

`condr` natively recognizes and schedules the mainstream terminal AI Agents. `<target>` accepts the custom alias given at `agent start` (`[a-z][a-z0-9_-]{0,31}`), or the ID of the Pane it runs in.

#### Running and coordinating

```bash
# Scan and list the installed, supported Agent CLI tools on the Server's PATH
condr agent available

# Query every active Agent process, its state, what blocks it or why it failed (detail) and native session ID
condr agent list

# Initialize and start an Agent in an idle Pane and wait until it is ready; default timeout 30 s (30000ms)
condr agent start <name> --kind <kind> --pane <id> [--timeout <ms>] [-- extra args...]

# Issue a task prompt; --wait blocks until the Agent returns the target state (by default idle, done, blocked or error)
# --until and --timeout require --wait
condr agent prompt <target> <text> [--wait] [--until <state>] [--timeout <ms>]

# Block while waiting for the Agent's state to change (asynchronous polling, long-task sync); sends no input
# Default timeout 120 s (120000ms)
condr agent wait <target> [--until <state>] [--timeout <ms>]
```

*Supported kinds (`--kind`)*: `claude`, `codex`, `opencode`, `pi`, `omp`, `antigravity`, `grok`, `cursor`, `copilot`, `kimi`, `qwen`, `kilo`, `codebuddy`, `vibe`, `goose`, `minimax`.

A recognition-only Agent makes `agent wait` and `agent prompt --wait` fail immediately with `agent_reports_no_state` (see [Support levels](/docs/using/agents/#support-levels)).

#### Hook integration

```bash
# View a given Agent's state-reporting hooks: installed / outdated / missing / unsupported (recognition only)
condr agent hooks status <kind>

# Automatically configure or clean up the integration hooks for the given Agent; edits this machine only
condr agent hooks install <kind>
condr agent hooks uninstall <kind>
```

#### Condr Skill

```bash
# View the Condr Skill's state overall and in the folder each Agent on PATH reads: installed / outdated / missing
condr agent skill status

# Write the Skill into the shared ~/.agents/skills and the own folder of each Agent on PATH that has one (Claude Code, CodeBuddy Code), or remove every copy; edits this machine only
condr agent skill install
condr agent skill uninstall
```

---

### `task`

Tasks are written-down work an Agent starts on (see [Tasks](/docs/using/tasks/)). Each Device's Server keeps its own; `<id>` is a Task's id, the whole UUID `task create` and `task list` print. Run inside a Pane, an omitted `<id>` means the Task holding that Pane's Workspace.

```bash
# List the Tasks to do and started; --archived lists the archived ones (no descriptions in a list)
condr task list [--archived]

# Show one Task, with its description
condr task get [<id>]

# Write a Task; --description-file - reads the description from stdin
condr task create --title <text> [--description <text> | --description-file <path|->] [--repository <workspace id>]
condr task edit [<id>] [--title <text>] [--description <text> | --description-file <path|->] [--repository <workspace id>]

# Start an Agent on it, where the GUI would by default, or in a Workspace, a new worktree or where it was last worked
# Returns .workspace, .tab and .pane; --focus asks every connected GUI to show the Workspace
# --from <ref> is where the new worktree's branch starts, fetched first when it is a remote one
condr task start [<id>] --kind <kind> [--workspace <id> | --worktree [<branch>] [--from <ref>] [--trust] | --continue] [--focus]

# Archive it; its Workspace closes and its worktree goes only when asked (--remove-worktree needs --close-workspace)
condr task archive [<id>] [--close-workspace] [--remove-worktree]

# Put an archived Task back in To do, or delete a Task that is in To do or archived
condr task restore [<id>]
condr task delete [<id>]
```

A started Task's Agent is given one sentence: read the Task's file in the Server's data directory and do the task it describes. Errors include `task_not_found`, `no_task`, `task_starting`, `task_started`, `workspace_has_task`, `where_required` (nowhere to start by default: name one) and `feature_unavailable` (a Server that does not know Tasks).

---

### `team`

Teams are Roles a Leader Agent brings in, and the messages between them (see [Teams](/docs/using/teams/)). Each Device's Server keeps its own. Run inside a Pane, a run command means the run that Pane is a Member of, else its Workspace's; that Pane is also who starts, sends and brings in. Elsewhere name the run with `--run <id>` or `--workspace <id>`.

```bash
# The Device's Teams (no prompts in a list); one as JSON, every prompt included
condr team list
condr team get <team>

# Create a Team from get's JSON, or replace the one its "team" id names; delete one
condr team set --file <path|->
condr team delete <team>

# Start a run: the Leader in a new Tab of the Pane's Workspace, the Team log beside it
condr team start <team> [<text> | --message-file <path|->] [--workspace <id>]

# In a run: bring in or remove a Member (the Leader, or no Member), send, look, stop
condr team member add <role> [<text> | --message-file <path|->]   [--run <id> | --workspace <id>]
condr team member remove <member>                                [--run <id> | --workspace <id>]
condr team send <to> [<text> | --message-file <path|->]           [--run <id> | --workspace <id>]
condr team status                                                [--run <id> | --workspace <id>]
condr team log                                                   [--run <id> | --workspace <id>]
condr team stop [--close-members]                                [--run <id> | --workspace <id>]
```

`<to>` is a Member's name (`dev-2`), a Role's name (every Member of it), `leader` or `requester`. `start` and `member add` return `.run`, `.tab` and `.member` with its `.pane`, and `.warnings` when the Agent's hooks are missing. Errors include `team_not_found`, `invalid_team`, `name_taken`, `team_run_going`, `no_team_run`, `team_run_ended`, `not_allowed`, `role_not_found`, `member_not_found`, `team_full`, `agent_unavailable` and `feature_unavailable` (a Server that does not know Teams).

---

### `port`

```bash
# Forward ports of a remote device to this computer until Ctrl+C. Each port is REMOTE or LOCAL:REMOTE;
# LOCAL 0 lets the system choose. Prints one JSON line once every port listens.
condr --device my-server port forward 5173 8080:80
```

The local port is taken as written; a taken one fails with `port_in_use`. Run it in the background or another Pane, and read its first line to know the forward is ready. A lost connection exits with `connection_lost`.

---

### `file`

```bash
# Download one file of a Workspace on a remote device; defaults to its name in the current directory
condr --device my-server file download docs/report.pdf --workspace 3

# Upload one file into a Workspace on a remote device
condr --device my-server file upload ./hero.png public/hero.png --workspace 3
```

Paths are relative to the Workspace's root directory; directories are refused. An existing target, here or there, fails with `already_exists` unless `--replace` is given. Progress shows on stderr when it is a terminal. Both commands need `--device`.

---

### `device`

```bash
# List every remote device configured in config.toml, with connectivity (reachable) and remote workspace count
condr device list
```

> Tip: adding, renaming and removing devices is best done visually in the GUI sidebar; the command line only reads that configuration.

---

## Automation and scripting conventions

### Output conventions

1. **Structured data (JSON)**: apart from `pane read`, which prints raw terminal characters, and the `server` group, which prints interactive text by default, every other subcommand **prints machine-readable standard JSON by default**. `server status`, `autostart`, `install` and `uninstall` also print JSON with `--json`.
2. **Error output (stderr)**: on a business-logic or network error, the command prints standard JSON to standard error (stderr):

```json
{
  "error": {
    "code": "pane_not_found",
    "message": "pane 9 not found"
  }
}
```

*Note: the `server` daemon commands report errors as interactive text (starting with `error: `).*

### Exit Codes

| Code | Type | When |
| --- | --- | --- |
| `0` | **Success** | The command ran and returned normally. |
| `1` | **Runtime Error** | Business-logic failure, resource not found, permission denied or network unreachable. Stderr carries the error. |
| `2` | **Usage Error** | A missing required argument, an unknown option or a flag that failed to parse. |

### Common Error Codes

In scripts, parse `error.code` for targeted fault handling. A code the Server gives is the kind of its failure, the same name every Condr client acts on; one this table does not list comes with a `message` to show:

| Code | Cause and suggested handling |
| --- | --- |
| `server_not_running` | The Server is not started. Bring it up first with `condr server start`. |
| `feature_unavailable` | The device runs a Condr too old for `port forward` or `file`; update it. |
| `already_exists` | `file download` or `file upload` found its target; pass `--replace` to overwrite it. |
| `no_current_pane` | Running outside Condr, or with `--device`, without an explicit Pane ID. |
| `cwd_required` | Creating a Workspace across machines with `--device` without passing an absolute `--cwd` path. |
| `directory_required` | `workspace clone` with `--device`, or with a URL no directory name follows from, without a `<directory>`. |
| `invalid_clone_url` | The URL is empty, holds quotes or control characters, is over 2048 bytes, or is a relative local path. |
| `workspace_not_found` / `tab_not_found` / `pane_not_found` | The given entity ID does not exist or is already closed. |
| `pane_busy` | The target pane already holds an Agent or a pending launch, or its shell is not ready yet. |
| `agent_timeout` | The target state was not reached within the timeout set for `agent start`, `agent prompt` or `agent wait`. |
| `not_authorized` | This machine's Device key is not on the target device's paired list, or has been revoked. |
| `local_only` | Tried to run `agent hooks` or `agent skill` remotely through `--device`; they only run locally on the target machine. |
| `not_in_repository` | `worktree create` or `worktree list` named a Workspace that is in no Git repository. |
| `git_failed` | Git itself failed, such as on a missing commit or an unreadable object; `message` carries its reason. |
| `server_stopping` | The Server is stopping and takes no more changes. Run the command again once it is back. |
| `internal_error` | The Server failed to answer; its log holds the reason. |
