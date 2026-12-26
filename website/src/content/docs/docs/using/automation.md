---
title: Agent orchestration
description: Environment variable injection, Condr Skill installation, command-line multi-Agent orchestration, and prompt examples
---

Agents running inside Condr terminal Panes can use the `condr` command-line tool to control Workspaces, Tabs, Panes and other Agents for multi-Agent collaboration, cross-Device scheduling and automated orchestration.

## Environment and behavior

When a process runs inside a Condr terminal Pane, or an Agent in a [Chat](/docs/using/chats/) starts it, the Server injects the following environment variables automatically:

- `CONDR_ENV=1`: Indicates that the process runs inside a Condr Pane.
- `CONDR_PANE_ID`: The ID of the current Pane.
- `CONDR_SOCKET_PATH`: The socket path used to connect to the local Condr Server.
- `CONDR_BIN_PATH`: The absolute path of the `condr` executable.
- `CONDR_WORKSPACE_ROOT`: The Root Directory of the current Workspace.
- `CONDR_REPOSITORY_ROOT`: For a Worktree Workspace, the Root Directory of its parent repository, from which Setup scripts copy or link files.

Running a `condr` command directly in a Pane (for example, `condr pane split`) targets the current Workspace and Tab by default. Apart from `pane read`, which outputs plain text, commands output JSON by default so Agents can parse responses.

## Condr Skill

The Condr Skill provides Agents with instructions for operating Condr through the `condr` CLI.

- **Interface and command-line installation**: Open **Settings › Agent integrations** and click **Install** under **Condr Skill**; remote Devices install it from their own Settings page. Alternatively, run in a terminal:

  ```sh
  condr agent skill install
  ```

  Condr writes the bundled Skill into the shared `~/.agents/skills/condr/` directory read by most Agents; when Claude Code or CodeBuddy Code is on `PATH`, Condr also writes to their dedicated skills directories. Installation requires no network access, Node or git. On every Server startup thereafter, Condr updates the Skill to match the current `condr` version. Run `condr agent skill status` to inspect status per Agent, and `condr agent skill uninstall` to remove every copy (after removal, copies are not written again automatically).
- **Manual export**: To inject instructions manually into a prompt, print the full Skill text directly:

  ```sh
  condr --skill
  ```

:::tip
When running an Agent inside a sandbox, ensure the sandbox allows access to the socket path given by `CONDR_SOCKET_PATH`.
:::

## Command-line orchestration

### Panes and Agents

- **Pane and Tab creation**:

  ```sh
  condr pane split --direction right
  condr tab create
  ```

- **Agent startup and naming**: Start an Agent in an idle Pane and assign a name for subsequent commands:

  ```sh
  condr agent start reviewer --kind claude --pane 12
  ```

- **Prompting and state waiting**: Passing `--wait` blocks until the Agent reaches `idle`, `done`, `blocked` or `error`; `condr agent wait` waits for a state transition without sending a prompt:

  ```sh
  condr agent prompt reviewer "Review the changes in src/auth.rs and list potential issues" --wait
  condr agent wait reviewer
  ```

- **Output reading and input sending**:

  ```sh
  condr pane read 12 --lines 50
  condr pane run 12 "npm test"        # paste the command and press Enter
  condr pane send-keys 12 enter       # send specific keys (such as enter, esc, ctrl+c)
  ```

:::note
`agent start`, `agent wait` and `--wait` require the Agent to report state (either a version supporting the Program Status Protocol, or installed Hooks; see [Agent integrations](/docs/using/agents/#state-sources-and-hooks)). Recognition-only Agents (Goose, MiniMax Code) cause wait commands to return `agent_reports_no_state` immediately; other Agents that have not yet reported state cause wait commands to time out.
:::

### Chats

An Agent started with `--chat` runs in a [Chat](/docs/using/chats/) and returns answers as JSON, with no terminal output to parse:

```sh
condr agent start reviewer --kind claude --pane 12 --chat
condr agent prompt reviewer "Review the changes in src/auth.rs" --wait   # returns .outcome and .answer
condr agent requests reviewer                                            # what it is waiting for
condr agent answer reviewer <request id> --allow
```

A message sent while the Agent works is queued. Messages, answers and interrupts have the same effect whether they come from a person, a script or another Agent, and the conversation shows who sent them. `agent prompt --replace` [edits](/docs/using/chats/#editing-a-message) an earlier message, and `agent fork` opens a second Chat from the same conversation.

### Isolated Worktrees

Run `condr worktree create <branch> --from origin/main --agent <kind> --prompt "…"` to give each Agent an isolated Git Worktree checkout and start the Agent in it, avoiding conflicting edits across parallel runs (see [Worktrees and run configurations](/docs/using/worktrees/) and [CLI reference](/docs/reference/cli/#worktree)).

### Tasks

Run `condr task start` to open a Workspace or create a Worktree for a recorded Task and start an Agent on it (see [Tasks](/docs/using/tasks/) and [CLI reference](/docs/reference/cli/#task)).

### Teams

Run `condr team start` to start a Team run from saved Roles, letting the Leader add Members as needed and exchange messages between them (see [Teams](/docs/using/teams/) and [CLI reference](/docs/reference/cli/#team)).

### Cross-Device scheduling

Pass the `--device` flag before the command group to control a saved remote Device:

```sh
# List saved remote Devices
condr device list

# List Workspaces on the remote Device named build-box
condr --device build-box workspace list

# List Workspaces across all Devices
condr workspace list --all-devices
```

`--device` comes before the command group and takes the Device name shown in the sidebar; setting the `CONDR_DEVICE` environment variable allows omitting the flag. `server`, `agent hooks` and `agent skill` act on the local machine only and do not accept `--device`.

## Prompt examples

The following prompts can be sent directly to a lead Agent:

### Parallel investigation and summary

```text
In this Workspace, use condr to open three Panes and start a claude in each.
One traces the request's handling path, one checks test coverage, one looks for related past regressions.
None of them may modify files. Once all three Agents finish, read their output and merge it into one complete report for me.
```

### Code writing with live review

```text
Use condr to open a Pane next to this one and start codex in it, named reviewer.
From now on, whenever I ask you to complete a code change, send the code diff to reviewer for review, and once it finishes, summarize its review comments and report them to me.
```

### Remote Device testing and fixes

```text
Use condr --device build-box to open a Workspace in the ~/code/app directory on that remote machine,
start claude and have it run the full test suite and fix the failures. Once it finishes, read the final result and return it.
```

### Build log monitoring and fixes

```text
Use condr to run npm run dev in the left Pane, and monitor the left Pane's log from the right Pane with condr pane read.
As soon as a compile error is detected, extract the error message and start fixing the code.
```
