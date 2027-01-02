---
title: CLI reference
description: Command format, runtime context, common examples, subcommand reference, and output and error code conventions for the condr CLI
---

`condr` is the Server and command-line tool for Condr. It manages the local Server, operates on Workspaces, Tabs, Panes and Agents in a Session, and scripts multi-Device workflows.

Run `condr <group> <command> --help` to view the help text for a command.

## Command format

```text
condr [--device <name>] <group> <command> [args...]
condr [options]
```

### Notation

- `<arg>`: required argument.
- `[arg]`: optional argument (inside a Condr Pane, usually inherited from the current context).
- `a|b`: mutually exclusive options.
- `--`: passes all following arguments verbatim to the downstream process (such as a shell or Agent).

### Global options

| Option | Description |
| :--- | :--- |
| `--device <name>` | Target remote Device (matching the name configured in the sidebar), placed before the group or at the end of the command; defaults to `CONDR_DEVICE` when set. Not supported by the `server` group, `agent hooks` or `agent skill`. |
| `--skill` | Bundled Condr Skill text output without connecting to a Server |
| `-V, --version` | Version information output |
| `-h, --help` | Usage information output; invoking `condr` without a subcommand prints help and exits with code `2` |

## Context and runtime environment

`condr` resolves its default target and context from the runtime environment:

```text
[Current environment]
 ├── Inside a Condr Pane ──► reads CONDR_SOCKET_PATH / CONDR_PANE_ID
 │                           Workspace, Tab and Pane arguments can be omitted
 │
 ├── External terminal ────► connects to the local default Server socket
 │   (Bash/Zsh)               no current context; IDs must be passed explicitly
 │
 └── With --device ────────► connects to the remote Device's Server
                             local context does not apply; paths and IDs must be passed explicitly
```

:::note
When the Server is not running, commands outside the `server` group do not start it automatically and instead return error code `server_not_running` (exit code `1`).
:::

## Common examples

### Pane splitting and command execution

Split a new Pane to the right in the current Tab and run a build command in it:

```bash
# Split a Pane to the right and capture the new Pane ID
NEW_PANE=$(condr pane split --direction right | jq -r '.pane.pane_id')

# Send the command and press Enter
condr pane run "$NEW_PANE" "cargo build --release"
```

### Remote Device operations

Create a Workspace on the remote Device named `mac-mini` and read terminal output:

```bash
# Create a Workspace on the remote Device
condr --device mac-mini workspace create --cwd "/home/dev/project" --label "Backend"

# Read the last 50 lines of a remote Pane
condr --device mac-mini pane read 3 --lines 50
```

### Agent orchestration

Start an Agent in a Pane, send a prompt and wait until it finishes or waits for confirmation:

```bash
# Start Claude Code in the target Pane
condr agent start claude-agent --kind claude --pane 1

# Send a prompt and wait for idle, done, blocked or error (120 s timeout)
condr agent prompt claude-agent "Optimize the build configuration in the current directory" --wait --timeout 120000
```

## Command reference

### `server`

Manages the local Server lifecycle, network listeners and Device pairing. This group acts on the local machine only and does not support `--device`.

```bash
# Start the Server in the background; no-op when already running
# --listen and --p2p are written to the configuration file
condr server start [--listen <IP:PORT>] [--p2p] [--snapshot <path>]

# Restart the Server and restore layout from the latest snapshot; forbidden inside a Condr Pane
condr server restart [--listen <IP:PORT>] [--p2p] [--snapshot <path>]

# Stop the Server; exits with code 0 even when not running
condr server stop

# Foreground run for debugging; options apply to this run only and are not saved
condr server run [--listen <IP:PORT>] [--p2p] [--snapshot <path>] [--endpoint <path>]

# Running state, uptime, Session counts, recent errors and Autostart status; exits with code 1 when stopped
condr server status [--json]

# Enable or disable starting the Server at login (at boot on Linux); prints current state when omitted
condr server autostart [on|off] [--json]

# Install the current binary into the user directory and register PATH
condr server install [--start] [--restart] [--yes] [--json]

# Download the latest condr from the update channel, verify it and install it like install
condr server upgrade [--channel stable|nightly] [--force] [--restart] [--yes]

# Stop the Server and remove the binary and PATH entry (user data and logs remain)
condr server uninstall [--yes] [--json]

# Generate a one-time invite (valid for 10 minutes): QR code (when terminal is wide enough), pairing code,
# Hosts (with Direct enabled) and Peer-to-peer link; requires a running Server with Direct or Peer-to-peer enabled
condr server invite

# List paired remote Device fingerprints and connection states; requires a running Server
condr server clients

# Revoke a paired Device and disconnect it immediately; accepts a unique prefix; requires a running Server
condr server revoke <fingerprint or prefix>

# Bridge stdio to the local private socket; normally invoked automatically by SSH
condr server bridge [--endpoint <path>]
```

### `workspace`

```bash
# List Workspaces
# --all-devices aggregates all saved remote Devices in parallel; unreachable ones appear under unreachable
condr workspace list [--all-devices]

# Create a Workspace; --cwd defaults to the current directory (required with --device)
condr workspace create [--cwd <path>] [--label <name>] [--focus]

# Clone a repository into a new directory and open a Workspace there; the directory defaults to the name
# git derives under the current directory (required with --device). The first Pane types `git clone` once
# the shell shows its prompt; read that Pane for the result
condr workspace clone <url> [<directory>] [--label <name>] [--focus]

# Query Workspace metadata and its Tab and Pane counts
condr workspace get <id>

# Focus all connected windows on the Workspace
condr workspace focus <id>

# Rename the Workspace
condr workspace rename <id> <new name>

# Close the Workspace and terminate all of its terminal processes (disk files remain)
condr workspace close <id>
```

### `worktree`

```bash
# Create a Managed Worktree for a repository Workspace, check out <branch> and open a Workspace for it.
# --parent defaults to the calling Pane's Workspace, or the parent repository when called inside a worktree.
# When the branch does not exist: creates from --from (local branch or remote branch such as origin/main,
# fetched first with the local git fetch; fetch failures appear in .warnings); without --from, creates from
# and tracks the remote branch of the same name; otherwise creates from the repository HEAD.
# --agent starts that Agent in the new Workspace's first Pane (named after the branch), with --prompt as
# its first prompt (`-` reads stdin), after the condr.toml setup finishes. --trust approves and runs the
# setup; without --trust, an unapproved setup is skipped.
# With --chat, a folder the Agent does not trust yet is reported in .warnings; the Chat then waits with
# --prompt queued until `condr agent trust`, unless --trust-folder consents
# Returns .workspace, .tab, .root_pane, .setup (null without setup; otherwise running, succeeded,
# failed … or skipped: …) and .agent
condr worktree create <branch> [--parent <id>] [--from <ref>] [--trust] [--agent <kind> [--chat [--trust-folder]] [--prompt <text|->]] [--focus]

# List the repository's linked worktrees, Workspaces open on them, and local and remote branches from last fetch
condr worktree list [--parent <id>]

# Open an existing linked worktree; Condr does not remove worktrees it did not create
condr worktree open <path> [--parent <id>] [--focus]

# Remove a Managed Worktree and close its Workspace. Runs condr.toml teardown first when approved
# (--trust approves it; --skip-teardown skips it). Refuses when uncommitted or untracked changes exist
# unless --force is passed (those changes are lost); keeps the branch unless --delete-branch is passed,
# and branches that cannot be deleted remain with the reason in notices
condr worktree remove <workspace id> [--force] [--delete-branch] [--trust | --skip-teardown]
```

Example creating an isolated Worktree for one Agent: `condr worktree create fix-login --from origin/main --trust --agent claude --prompt "Fix the login redirect"`. An invalid branch or start point returns `rejected` with Git's reason. Calling `agent start` in a worktree whose Setup is still running waits for it to finish; a failed Setup returns `setup_failed`.

### `tab`

```bash
# List Tabs, optionally filtered by Workspace
condr tab list [--workspace <id>]

# Create a Tab; the shell inherits the current Pane's working directory by default
# --workspace is required outside Condr or with --device
condr tab create [--workspace <id>] [--label <name>] [--focus]

# Query, focus or rename a Tab
condr tab get <id>
condr tab focus <id>
condr tab rename <id> <new name>

# Close the Tab; closing the last Tab also closes its parent Workspace
condr tab close <id>
```

### `pane`

When `[id]` is omitted, commands target the Pane in the current context.

#### Layout and management

```bash
# List all Panes and their associated Agent states
condr pane list [--workspace <id>]

# Query a specific Pane or the current Pane
condr pane get <id>
condr pane current

# Split a Pane and start the default shell in the same directory
condr pane split --direction right|down [--focus] [id]

# Focus a Pane (switching all windows to its Tab), or move focus by direction
condr pane focus [--direction <left|right|up|down>] [id]

# Resize an edge by direction; default step 0.05
condr pane resize --direction <left|right|up|down> [--amount <ratio>] [id]

# Swap positions with the adjacent Pane in the given direction
condr pane swap --direction <left|right|up|down> [id]

# Move a Pane to the given side of a target Pane
condr pane move --to <target id> --side <left|right|up|down> [id]

# Zoom the current Pane or restore the multi-Pane layout
condr pane zoom [--on|--off] [id]

# Print the current Tab's split tree as JSON (including Pane bounds and neighbors)
condr pane layout [id]

# Name a Pane; an empty name ("") restores the automatic title
condr pane rename <id> <name>

# Terminate processes in the Pane and close it; closing the last Pane also closes its Tab
condr pane close <id>
```

#### Reading and input

```bash
# Read terminal text from a Pane (including scrollback; last 80 lines by default)
condr pane read <id> [--lines <N>]

# Write raw text to the terminal (without pressing Enter)
condr pane send-text <id> <text>

# Send control keys or key combinations: enter, esc, tab, ctrl+c, alt+shift+x, f1~f20
condr pane send-keys <id> <keys...>

# Write command text and send enter to execute it
condr pane run <id> <command>
```

### `agent`

`<target>` accepts the name assigned at `agent start` (matching `[a-z][a-z0-9_-]{0,31}`), or the ID of the Pane running it.

#### Running and control

```bash
# List installed, supported Agent CLIs on the Server's PATH
condr agent available

# List running Agents, their states, block or failure detail and native session IDs
condr agent list

# Start an Agent in an idle Pane and wait until ready; default timeout 30 s (30000ms)
condr agent start <name> --kind <kind> --pane <id> [--timeout <ms>] [-- extra args...]

# Send a prompt; --wait blocks until the target state (default: idle, done, blocked or error)
# --until and --timeout require --wait
condr agent prompt <target> <text> [--wait] [--until <state>] [--timeout <ms>]

# Block until the Agent enters the target state without sending input; default timeout 120 s (120000ms)
condr agent wait <target> [--until <state>] [--timeout <ms>]
```

Supported kinds (`--kind`): `claude`, `codex`, `opencode`, `pi`, `omp`, `antigravity`, `grok`, `cursor`, `copilot`, `kimi`, `qwen`, `kilo`, `codebuddy`, `vibe`, `qoder`, `qodercn`, `mimo`, `goose`, `minimax`.

For recognition-only Agents, `agent wait` and `agent prompt --wait` immediately return error code `agent_reports_no_state`; see [Support levels](/docs/using/agents/#support-levels).

#### Chats

Commands for an Agent in a [Chat](/docs/using/chats/). `agent prompt`, `agent wait` and `agent list` take both kinds of Agent; the others return `agent_not_chat` for one in a terminal.

```bash
# Start an Agent as a Chat, which takes the place of the idle shell in the Pane
# --trust-folder consents to the hooks and MCP servers the folder brings; without it, a Chat in a folder
# the Agent does not trust yet waits in the Pane and the command returns folder_not_trusted
condr agent start <name> --kind <kind> --pane <id> --chat [--trust-folder]

# Continue a past conversation in its own folder, in a terminal or with --chat; --here uses the Pane's directory
condr agent start <name> --kind <kind> --pane <id> --resume <session id> [--here] [--chat]

# Send a message; it is queued while the Agent works, or joins the current turn with --steer
# if the Agent can take it then
# Returns .status (delivered or queued) and .message_id. --wait waits for that message's own turn and adds
# .outcome (completed, interrupted, failed, lost, unknown, blocked or timeout), .answer and .requests
condr agent prompt <target> <text> [--steer] [--wait] [--timeout <ms>]

# Edit a message, by its .id in `agent read`: the conversation goes back to before it, files are not restored.
# --end-processes ends the commands the Agent left running, without which they are an other_processes error
condr agent prompt <target> <text> --replace <message id> [--end-processes] [--wait] [--timeout <ms>]

# Open another Chat that begins with this one's turns up to --through (default: the last one that is over).
# Returns .pane_id
condr agent fork <target> [--through <turn id>]

# Read the last turns: messages, answers, tool calls and requests
condr agent read <target> [--turns <n>]

# List the requests waiting for an answer, and answer one
condr agent requests [<target>]
condr agent answer <target> <request id> --allow
condr agent answer <target> <request id> --deny [--reason <text>]
condr agent answer <target> <request id> --option <id>
condr agent answer <target> <request id> --answers '{"<question id>": ["<option id or own words>"]}'

# Interrupt the current turn, which pauses the queue; continue a turn that was cut off, or a paused queue
condr agent interrupt <target>
condr agent continue <target>

# List the .subagents at work and the .background commands the Agent left running, and stop one by its .id.
# The turn and everything else go on
condr agent background <target>
condr agent stop <target> <id>

# Trust the folder a Chat asks about, which the Agent remembers
condr agent trust <target>

# Change the mode, model, effort, Fast mode or Ultracode of this Chat only
condr agent set <target> [--mode <mode>] [--model <model>] [--effort <effort>] [--fast on|off] [--ultracode on|off]

# List past conversations, newest first; defaults to the current Workspace
condr agent sessions [--workspace <id> | --all] [--kind <kind>] [--search <text>]
```

`pane read` and `pane send-*` return `pane_not_terminal` for a Chat. `worktree create --agent` and `task start` also accept `--chat`, and `worktree create --chat` accepts `--trust-folder`.

#### Hook integration

```bash
# Hook status for an Agent: installed / outdated / missing / unsupported (recognition-only Agents)
condr agent hooks status <kind>

# Install or uninstall Hooks for an Agent; modifies the local machine only
condr agent hooks install <kind>
condr agent hooks uninstall <kind>
```

#### Condr Skill

```bash
# Overall Condr Skill status and status in each Agent folder on PATH: installed / outdated / missing
condr agent skill status

# Install Skill into shared ~/.agents/skills and dedicated folders of Agents on PATH (Claude Code, CodeBuddy Code),
# or remove all copies; modifies the local machine only
condr agent skill install
condr agent skill uninstall
```

### `task`

A Task is a written work item for an Agent to carry out (see [Tasks](/docs/using/tasks/)). Each Device's Server stores its own Tasks; `<id>` is the full UUID printed by `task create` and `task list`. Inside a Pane, omitting `<id>` targets the Task holding that Pane's Workspace.

```bash
# List To do and started Tasks; --archived lists archived items (lists omit descriptions)
condr task list [--archived]

# Show one Task including its description
condr task get [<id>]

# Create or edit a Task; --description-file - reads the description from stdin
condr task create --title <text> [--description <text> | --description-file <path|->] [--repository <workspace id>]
condr task edit [<id>] [--title <text>] [--description <text> | --description-file <path|->] [--repository <workspace id>]

# Start an Agent on a Task: uses the GUI default location, or a Workspace, new worktree or last location
# Returns .workspace, .tab and .pane; --focus asks all connected windows to show the Workspace
# --from <ref> sets the new worktree branch start point; remote branches are fetched first
condr task start [<id>] --kind <kind> [--chat] [--workspace <id> | --worktree [<branch>] [--from <ref>] [--trust] | --continue] [--focus]

# Archive a Task; closes its Workspace or removes its worktree only when requested
# (--remove-worktree requires --close-workspace)
condr task archive [<id>] [--close-workspace] [--remove-worktree]

# Restore an archived Task to To do; delete a To do or archived Task
condr task restore [<id>]
condr task delete [<id>]
```

When a Task starts, the Agent receives a single initial instruction to read the Task file in the Server's data directory and perform the described work; with `--chat` it receives the title and description as its first message. Related error codes include `task_not_found`, `no_task`, `task_starting`, `task_started`, `workspace_has_task`, `where_required` (no default location; specify one explicitly) and `feature_unavailable` (the target Server does not support Tasks).

### `team`

A Team is a set of Roles whose Agents work in a group chat (see [Teams](/docs/using/teams/)). Each Device's Server stores its own Teams. Inside a Pane, commands default to the group chat that Pane is a Member of, or else the one it started, or else the only one in its Workspace; otherwise specify `--group <id>`, the ID of the group chat's Pane.

```bash
# List Teams on the Device (without Role prompts); inspect one Team as JSON (with all prompts)
condr team list
condr team get <team>

# Create a Team from get's JSON format, or replace the Team named by "team"; delete a Team
condr team set --file <path|->
condr team delete <team>

# Open a Team's group chat in a new Tab, with a first message or without
condr team start <team> [<text> | --message-file <path|->] [--workspace <id>]

# Write in the group chat: to the Leader, to whoever the text names with @, or to each --to
condr team send [<text> | --message-file <path|->] [--to <name>]... [--reply <entry>] [--group <id>]

# Read what was said, the last 50 entries by default; show the Members and what each is doing
condr team log [--last <n>]                                       [--group <id>]
condr team status                                                 [--group <id>]

# Add a Member of a Role, with its first message or without; remove one
condr team member add <role> [<text> | --message-file <path|->]   [--group <id>]
condr team member remove <member>                                 [--group <id>]

# Interrupt every Member; let a paused group chat go on
condr team stop                                                   [--group <id>]
condr team continue                                               [--group <id>]
```

`<name>` accepts a Member name (such as `dev-2`), `leader`, `all`, `requester` (the Pane whose Agent started the group chat) or `user` (shown in the group chat, without waking anyone). `<entry>` is an `.entries[].id` from `team log`.

`start` and `status` return `.group`, `.workspace`, `.members[]` (`name`, `role`, `agent`, `pane`, `agent_status`, `detail`, `waiting`) and `.paused` (`wakes`, `restarted` or `stopped`) when the group chat is paused; `start` also returns `.tab`. `send` returns `.to`, and `.queued` when the message waits. Related error codes include `team_not_found`, `invalid_team`, `name_taken`, `group_not_found`, `group_required` (several group chats match; specify `--group`), `role_not_found`, `member_not_found`, `message_not_found`, `team_full`, `queue_full`, `nothing_to_continue`, `not_allowed` (the Leader cannot be removed), `agent_unavailable` and `feature_unavailable` (the target Server does not support group chats).

### `port`

```bash
# Forward remote Device ports to the local machine until Ctrl + C. Each port is REMOTE or LOCAL:REMOTE;
# LOCAL 0 lets the OS assign a port. Prints one JSON line once all ports are listening.
condr --device my-server port forward 5173 8080:80
```

The local port binds strictly to the specified number and returns `port_in_use` when occupied. The command can run in the background or in another Pane; reading its first output line indicates that forwarding is ready. A dropped connection exits with `connection_lost`.

### `file`

```bash
# Download a single file from a remote Workspace; defaults to the same filename in the current directory
condr --device my-server file download docs/report.pdf --workspace 3

# Upload a single file into a remote Workspace
condr --device my-server file upload ./hero.png public/hero.png --workspace 3
```

Paths are relative to the Workspace's Root Directory; directories are rejected. An existing target on either machine returns `already_exists` unless `--replace` is passed. Progress displays when stderr is a terminal. Both commands require `--device`.

### `device`

```bash
# List remote Devices saved in config.toml, including reachability (reachable) and remote Workspace count
condr device list
```

:::note
Adding, renaming and deleting remote Devices is performed in the desktop app sidebar; the CLI only reads the configuration.
:::

## Output, exit codes and error codes

### Output format

- **Standard output**: except for `pane read` (raw terminal text) and the `server` group (human-readable text by default), all subcommands print standard JSON by default. `server status`, `autostart`, `install` and `uninstall` also print JSON when passed `--json`.
- **Error output**: on a domain or network error, stderr receives JSON:

```json
{
  "error": {
    "code": "pane_not_found",
    "message": "pane 9 not found"
  }
}
```

Commands in the `server` group report errors as plain text prefixed with `error: `.

### Exit codes

| Code | Type | Description |
| :--- | :--- | :--- |
| `0` | Success | Command completed normally |
| `1` | Runtime error | Domain failure, missing resource, permission error or unreachable network; stderr contains the reason |
| `2` | Usage error | Missing required argument, unknown option or argument parse failure |

### Common error codes

Scripts can branch on `error.code`. Error codes from the Server match the `Failure` `kind` used across all Condr clients; unlisted codes also include a human-readable `message`:

| Code | Cause and handling |
| :--- | :--- |
| `server_not_running` | Server is not running; start it with `condr server start` |
| `feature_unavailable` | Target Device runs an older Condr that does not support the requested feature (such as `port forward`, `file`, `task` or `team`); update Condr on that Device |
| `already_exists` | Target file for `file download` or `file upload` already exists; pass `--replace` to overwrite |
| `no_current_pane` | Invoked outside Condr or with `--device` without an explicit Pane ID |
| `cwd_required` | Remote `workspace create` with `--device` omitted an absolute `--cwd` path |
| `directory_required` | `workspace clone` with `--device`, or with a URL from which no directory name can be derived, omitted `<directory>` |
| `invalid_clone_url` | URL is empty, contains quotes or control characters, exceeds 2048 bytes, or is a relative local path |
| `workspace_not_found` / `tab_not_found` / `pane_not_found` | Target entity ID does not exist or is already closed |
| `unavailable` | What the command needs is not available, such as the terminal of a Pane whose program has exited for `pane send-text`, `pane send-keys` or `pane run`; `message` provides the reason |
| `pane_busy` | Target Pane already holds an Agent or pending Agent launch, or its shell is not ready |
| `pane_not_terminal` | `pane read` or `pane send-*` was used on a Chat or a viewer Pane; use `agent read` and `agent prompt` for a Chat |
| `agent_not_chat` | The command works only for an Agent in a Chat |
| `chat_unsupported` | The Agent cannot run in a Chat |
| `folder_not_trusted` | The Agent does not trust the folder yet. The Chat waits in its Pane; run `condr agent trust` to consent, or pass `--trust-folder` when starting it |
| `folder_missing` | The folder of the conversation passed to `--resume` no longer exists; pass `--here` to continue in the Pane's directory |
| `conversation_not_found` | The Agent has no conversation with the ID passed to `--resume` |
| `conversation_open` | The conversation is already open in another Pane; `message` says which |
| `message_not_found` | The Chat has no message with the ID passed to `--replace`; it may have been edited already |
| `cannot_edit` | The message cannot be edited; `message` provides the reason |
| `cannot_fork` | The Agent cannot fork a conversation |
| `no_conversation` | `agent fork` was used on a Chat without a message, or with an unknown turn |
| `other_processes` | The Agent left commands running, which `message` lists; pass `--end-processes` to end them |
| `queue_full` | The Chat already holds 100 queued messages |
| `waits_for_itself` | An Agent used `--wait` on its own Chat |
| `nothing_to_continue` | `agent continue` found no turn that was cut off and no paused queue |
| `step_not_found` | `agent stop` was given an ID that is not in the conversation |
| `not_stopped` | The subagent or background task still runs, or its Agent cannot stop one alone; `message` provides the reason |
| `request_closed` | The request was answered already or withdrawn, or `agent trust` was used on a Chat that does not ask about its folder |
| `agent_timeout` | Target state was not reached within the timeout for `agent start`, `agent prompt` or `agent wait` |
| `not_authorized` | Local Device key is not in the target Device's paired list, or pairing was revoked |
| `local_only` | `--device` was passed to `agent hooks` or `agent skill`; those commands run only locally on the target machine |
| `not_in_repository` | Workspace passed to `worktree create` or `worktree list` is not inside a Git repository |
| `git_failed` | Git operation failed (such as a missing commit or unreadable object); `message` provides the reason |
| `server_stopping` | Server is shutting down and no longer accepts changes; retry after it restarts |
| `internal_error` | Server failed to produce an answer; inspect the Server log for the cause |
