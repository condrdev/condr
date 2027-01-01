---
name: condr
description: Operate Condr sessions through the condr CLI, including workspaces, tabs, terminal panes, and coding agents.
---

# Condr

A Condr Workspace holds Tabs, and a Tab holds Panes. A Pane is a terminal, or an agent's Chat. Inside a Pane, optional targets default to that Pane, its Tab or its Workspace.

- Results are JSON, and hold the ids the next command takes; `pane read` prints text.
- Options: `condr <group> <command> --help`.
- `condr` missing from PATH: `"$CONDR_BIN_PATH"` (PowerShell: `& $env:CONDR_BIN_PATH`).
- Connection refused by your sandbox: ask for access to the socket at `$CONDR_SOCKET_PATH`.

## Run a command in another Pane

```sh
condr pane split --direction right    # .pane.pane_id
condr pane run 12 "npm run dev"
condr pane read 12 --lines 100
condr pane send-keys 12 ctrl+c
```

`condr tab create` and `condr workspace create --cwd <path>` open a shell too, at `.root_pane.pane_id`.

## Give work to another agent

```sh
condr agent available                 # the kinds installed here
condr pane split --direction right    # .pane.pane_id
condr agent start reviewer --kind claude --pane 12
condr agent prompt reviewer "Review src/auth.rs" --wait --timeout 300000
condr pane read 12
```

Then act on `.agent.agent_status`, or on `.error.code` from stderr:

- `idle`, `done`: read its answer in the Pane.
- `blocked`: `.agent.detail` says what it asks. Read the Pane, answer with `pane send-keys`, then `agent wait`.
- `error`: `.agent.detail` says why.
- `agent_timeout`: still working. Repeat `condr agent wait reviewer --timeout 300000`.
- `unknown`, `agent_reports_no_state`: follow it with `pane read`. `condr agent hooks status <kind>` shows whether its state reporting is installed.

When `agent start` fails, or starts Codex, read the Pane and settle any dialog before you prompt.

`agent start --chat` opens a Chat instead, whose `prompt --wait` returns `.outcome` and `.answer`:

- `blocked`: settle each of `.requests` with `condr agent answer reviewer <request id>` and `--allow`, `--deny` or `--answers <json>`, then `agent wait` and `agent read`.
- `timeout`: still working. `agent wait`, then `agent read`.

Answer an agent when the user's request clearly covers it; bring everything else, and whatever cannot be undone, to the user.

## Run agents in parallel

Give each a worktree, and prompt each in the background:

```sh
condr worktree create feat/login --from origin/main --agent claude    # .agent.name, .root_pane.pane_id
condr agent prompt feat-login "Build the login page and commit it" --wait --timeout 300000
```

Finish by telling the user which branch holds what.

## Tasks and Teams

- Started on a Task: read the file your prompt names. `condr task get` shows the Task again.
- Record follow-up work the user wants kept: `condr task create --title "…" --description-file -`.
- Start an agent on a Task: `condr task start <task id> --kind claude`.
- Start a Team's group chat: `condr team start <team> "<request>"`. Its answers reach your prompt as `[<team> · <member>] …`; reply with `condr team send "…"`, `--to <member>` for one of them.

## Work on another Device

`condr device list` names them. Put `--device <name>` before the group in every command, and give ids explicitly:

```sh
condr --device build-box workspace create --cwd /home/me/app
condr --device build-box file download dist/app.tar.gz --workspace 4
condr --device build-box port forward 3000    # in the background; its first JSON line means it listens
```

## Only when the user asks

- Trust a repository's code: `--trust`, `--trust-folder`, `agent trust`
- Discard work: `--force`, `--delete-branch`
- Merge an agent's branch; archive or delete a Task
- "Always allow", or a looser mode for an agent
- `server stop` and `server restart`, which end every terminal, yours included; `server autostart`
