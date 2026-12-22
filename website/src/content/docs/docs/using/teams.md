---
title: Teams
description: Team and Role management, Team run startup and coordination, Team log, and command approval
---

A Team stores a set of Role definitions. A Team run starts its Leader first; the Leader adds Members as needed and passes messages between them through Condr.

## Team structure

Members in a Team can run different Agents, such as Claude Code as the Leader, Codex for implementation, and another Claude Code for review.

Condr starts the Agents, delivers messages and displays status. Specific delegation and scheduling are decided by the Leader through the `condr` commands listed in its Brief.

## Team management

Open **Experts** under **Tasks** near the top of the sidebar. Saved Teams on the current Device appear as cards above the **Full stack** template (Claude Code leading, adding Codex for development, Claude Code for review and Codex for testing as needed). Use the toolbar to switch Devices: each Device's Server stores its own Teams.

- **Read-only view and editing**: Click a card to inspect a Team read-only, then click **Edit** to open the form; click **New team** or **Use template** on a template to open a new Team form.
- **Name and description**: Enter **Name** and **Description**.
- **Max members**: The maximum number of concurrent Members in one run, including the Leader, from 1 to 16.
- **Roles**: Up to 8 Roles. Each Role has a name (starting with a lowercase letter, using lowercase letters, digits and `-`, and not ending in `-` followed by digits, such as `dev` or `review`), an Agent, a **Description** read by the Leader to decide when to add a Member, and a **Prompt** sent to its Members. Exactly one Role is the **Leader** and sits first; open a Role's **⋯** menu and choose **Make Leader** to change it.
- **Save confirmation**: Nothing is written until **Save** is clicked; clicking **Cancel** or leaving with unsaved changes prompts for confirmation.

From the command line, a Team is read and written as JSON:

```bash
condr team get "full stack" > team.json   # includes all Roles and Prompts
condr team set --file team.json           # create, or replace the Team named by its "team" id
```

## Team run startup

- **Interface entry**: Click **Start** on a Team card or detail page, select a Workspace and enter the request; when left empty, the Leader works on the Task associated with that Workspace. Once the Leader starts, Condr switches to the new Tab created for the run.
- **Command-line entry**: Either a user or an Agent can start a run from the command line:

```bash
condr team start "full stack" "Fix the session expiry redirect"
```

When run inside a Pane, the Team run starts in that Pane's Workspace and that Pane becomes `requester`, allowing Members to report back to it; outside a Pane, pass `--workspace <id>`. A run started from **Experts** or outside any Pane has no `requester`: communication happens directly in the Leader's Pane, and user messages appear in the Team log as **You**.

Condr opens a Tab named after the Team containing the Leader's terminal beside the Team log, and instructs the Leader to read its Brief first (the Workspace's Task if any, the request, each Role with its description, and available commands). Each Workspace can have at most one active Team run at a time.

## Leader commands

```bash
condr team member add dev "Move the session check into auth/session.rs"   # add Member dev-1
condr team send dev-1 "Also update the tests"     # send to a specific Member
condr team send dev "Stop and report"             # send to every Member of a Role
condr team send requester "Done: see the diff"    # send to the Pane that started the run
condr team status                                 # show Members, states and queued messages
condr team member remove dev-1                    # close that Member's Pane
condr team stop [--close-members]                 # end the run; Panes stay open by default
```

Each Member opens in its own Pane beside the others, with up to 6 terminals per Tab. After starting, a Member reads its Brief, which contains its assignment, its Role's Prompt and how to report (`condr team send leader "…"`). Only the Leader, or a user outside the run, can add or remove Members and stop the run.

All Members share the Workspace's files. Assignments should cover non-overlapping scopes, and review Members should read without modifying files. See [`condr team`](/docs/reference/cli/#team) for all commands and flags.

## Message delivery

`condr team send` does not block the sender and returns immediately. When the recipient Agent returns to its input prompt, Condr combines all queued messages into one prompt and types it in, prefixing each line with `[team · from dev-1 (Pane 13)]`; while the Agent is working, messages wait in the queue. Long messages are written to a file and the prompt line gives the file path.

## Team log

The top of the Team log view displays the Team and its Members. Each Member chip shows its Agent, state and count of queued messages; clicking a chip jumps to that Member's Pane.

Messages below are grouped under their sender, starting with `@` to mark recipients; messages sent by the user have a vertical bar along the left side. An icon next to the timestamp shows delivery status: a check mark for delivered, a clock for waiting, and a warning icon when undelivered because the recipient's Pane closed or the run ended; hovering shows per-recipient delivery status.

Running `condr team log` prints the same content. The Team log is kept until the Workspace's Task is archived or deleted, or, when there is no Task, until the Workspace closes.

## Command approval

Most Agents ask for approval before running commands, causing the Leader to enter Blocked state each time it calls `condr`, until approved by the user. In Claude Code, allow the command permanently, or add the following rule to `.claude/settings.json`:

```json
{ "permissions": { "allow": ["Bash(condr team:*)"] } }
```

Other Agents have their own command-approval settings where `condr team` can be allowed. Condr delivers messages only when it knows an Agent is back at its input prompt, so Agents that do not report their own state require Hooks (`condr agent hooks install <agent>`; see [Agent integrations](/docs/using/agents/#state-sources-and-hooks)). When Hooks are missing, `condr team start` and `condr team member add` emit a warning.
