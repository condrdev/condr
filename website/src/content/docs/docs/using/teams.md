---
title: Teams
description: Keep a set of Roles, start a Leader Agent that brings in Members of each, and let them hand results to each other instead of copying them by hand.
---

When one Agent writes and another reviews, or one splits the work and others each take a part, the tedious part is carrying results between them. A **Team** keeps the Roles once; a **Team run** starts its **Leader**, which brings in **Members** by Role and passes them messages through Condr. Members can be different Agents: Claude Code leading, Codex writing, another Claude Code reviewing.

Condr only starts the Agents, carries the messages and shows them. Who does what, and when, is the Leader's call, through the `condr` commands its Brief lists.

## Keeping a Team

Open **Experts**, under **Tasks** at the top of the sidebar. It shows your Teams as cards, and under them the **Full stack** template: a Claude Code lead that brings in Codex devs, a Claude Code reviewer and a Codex tester. With more than one Device, choose the Device in the toolbar: each Device's Server keeps its own Teams, since its Agents run there.

A card shows its Team read-only. **Edit** turns it into a form, as **New team** and the template's **Use template** do for a new one:

- **Name** and **Description**.
- **Max members**: how many Members a run may have at once, the Leader included, 1 to 16.
- **Roles**: up to eight. Each has a name (lowercase letters, digits and `-`, such as `dev` or `review`), an Agent, a **Description** the Leader reads to decide when to bring one in, and a **Prompt** its Members read. One Role is the **Leader**, first in the list; **Make Leader** is in each Role's **⋯**.

Nothing is kept until **Save**; **Cancel** and leaving with changes ask first. The same Team is JSON in the CLI:

```bash
condr team get "full stack" > team.json   # every Role and prompt
condr team set --file team.json            # create, or replace the one its "team" id names
```

## Starting a run

Choose **Start** on a Team's card or page, pick the Workspace, and say what to do, or leave it empty for the Task the Workspace holds. Condr switches to the run's new Tab once the Leader starts.

A run also starts from the command line, by you or by an Agent:

```bash
condr team start "full stack" "Fix the session expiry redirect"
```

Run inside a Pane, the run starts in that Pane's Workspace and the Pane becomes the **requester**, which Members can report back to; outside one, add `--workspace <id>`. Started from Experts or outside any Pane, a run has no requester: you talk to the Leader in its Pane, and the log shows what you sent as **You**. Condr opens a Tab named after the Team with the Leader's terminal and the **Team log** beside it, and starts the Leader on its **Brief**: the Task the Workspace holds, if any, the request, the Roles with their descriptions, and the commands. A Workspace has one run going at a time.

## What the Leader does

```bash
condr team member add dev "Move the session check into auth/session.rs"   # brings in dev-1
condr team send dev-1 "Also update the tests"     # one Member
condr team send dev "Stop and report"             # every Member of a Role
condr team send requester "Done: see the diff"    # the Pane that started the run
condr team status                                 # Members, their state, messages waiting
condr team member remove dev-1                    # closes its Pane
condr team stop [--close-members]                 # ends the run; Panes stay unless asked
```

Each Member opens in a Pane of its own beside the others, up to six terminals per Tab, and reads its own Brief: its assignment, its Role's prompt and how to report, `condr team send leader "…"`. Only the Leader, or you from outside the run, brings Members in or out.

**Messages** never wait on the sender: `send` returns at once. Condr types a message into its recipient when that Agent is at its prompt, all waiting messages together as one prompt, each line starting with `[team · from dev-1 (Pane 13)]`; while it works, they wait. A long message goes in a file and its line gives the path.

Members share the Workspace's files. Give each its own part, and keep reviewers to reading.

## The Team log

The Team log viewer reads like a group chat. On top are the Team and its Members, a chip each with its Agent, state and how many messages wait for it; click one to go to its Pane. Below, every message sits under its sender, starting with an @ for whom it was sent to, and a mark by its time says how delivery went: a tick once delivered, a clock while waiting, a warning when its recipient's Pane closed or the run stopped; hover it for each recipient. Your own messages have a line down their side. `condr team log` prints the same. It is kept until the Workspace's Task is archived or deleted, or, without a Task, until the Workspace closes.

## Allowing `condr`

Most Agents ask before running a command, so a Leader shows **Blocked** each time it runs `condr` until you allow it. In Claude Code, allow it once with "don't ask again", or add it to `.claude/settings.json`:

```json
{ "permissions": { "allow": ["Bash(condr team:*)"] } }
```

Other Agents have their own command-approval settings; allow `condr team` there. Messages reach an Agent only when Condr knows it is at its prompt, so install its hooks (`condr agent hooks install <agent>`) unless it reports its own state; `team start` and `member add` warn when they are missing.
