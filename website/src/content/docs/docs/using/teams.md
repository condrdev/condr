---
title: Teams
description: Teams and Roles, and the group chat where you and Agents from different vendors work together
---

A Team is a set of Roles, each played by an Agent. Started in a Workspace, it opens a group chat: you write in it, its Members answer in it and ask each other in it, and each Member works in a [Chat](/docs/using/chats/) of its own.

Members can run different Agents, such as Claude Code as the Leader, Codex for implementation, and another Claude Code for review. Any Agent that [supports Chat](/docs/using/chats/#supported-agents) can join; those missing from the Device are under **Unavailable** at the end of the Agent menu. All Members share the Workspace's files.

## Team management

Open **Experts** under **Tasks** near the top of the sidebar. Saved Teams on the current Device appear as cards above the **Full stack** template. Use the toolbar to switch Devices: each Device's Server stores its own Teams.

- **Read-only view and editing**: Click a card to inspect a Team read-only, then click **Edit** to open the form; click **New team** or **Use template** on a template to open a new Team form.
- **Name and description**: Enter **Name** and **Description**.
- **Max members**: How many Members a group chat may have at once, the Leader included, up to 16 and at least one for each Role.
- **Roles**: Up to 8 Roles. Each Role has a name (starting with a lowercase letter, using lowercase letters, digits and `-`, and not ending in `-` followed by digits, such as `dev` or `review`), an Agent, a **Description** that tells the others what to ask it for, and a **Prompt** for its Members. Exactly one Role is the **Leader** and sits first; open a Role's **⋯** menu and choose **Make Leader** to change it.
- **Model and permission mode**: What a Role's Members start with. **As set in the CLI** leaves it to the Agent's own configuration. Either can be changed later for one Member, in its Chat.
- **Save confirmation**: Nothing is written until **Save** is clicked; clicking **Cancel** or leaving with unsaved changes prompts for confirmation.

Saving or deleting a Team does not change group chats already open.

From the command line, a Team is read and written as JSON:

```bash
condr team get "full stack" > team.json   # includes all Roles and Prompts
condr team set --file team.json           # create, or replace the Team named by its "team" id
```

## Starting a group chat

- **Experts**: Click **Start** on a Team card or detail page and select a Workspace.
- **Command line**: A user or an Agent can start one, with a first message or without:

```bash
condr team start "full stack" "Fix the session expiry redirect"
```

The group chat opens in a Tab of its own with one Member for each Role. No Agent starts until its Member is first addressed or its Chat is opened. A Workspace can have any number of group chats.

## Who a message goes to

| Message | Goes to |
| :--- | :--- |
| No `@` | The Leader |
| `@dev` | `dev` only |
| `@dev @review` | Both, at the same time |
| `@all` | Every Member |
| A reply, without an `@` | Whoever wrote the message it replies to |

Type `@` to choose from a list. The composer shows who the message will go to. To reply, point at a message and click **Reply**.

Only those a message goes to start working; the others read it the next time they are addressed. What is written in a Member's own Chat stays there, and so does the answer to it.

A message to a Member at work waits above the composer, or joins what it is doing, depending on the [setting for sending](/docs/using/chats/#messages). A waiting message can be taken back to be edited.

## Members

On the right, each Member shows what it is doing and for how long. In a narrow Pane the Members are a row of icons at the top.

- **Open a Member**: Click it to see its whole Chat: commands, diffs, model and permission mode.
- **Add or remove**: **+** adds another Member of any Role, such as `dev-2`. The **⋯** menu of its opened Chat removes a Member; its conversation stays in the Agent's own records.
- **Who is at work**: A Member you wrote to shows what it is doing where its answer will appear. The others at work share one line below it; click the line to see each of them.
- **Answers**: When a Member finishes, its last answer appears in the group by itself. A Member that had nothing to say leaves a short line.
- **Members asking each other**: An `@` in a Member's answer passes the work on. After 50 such messages without one from you, the group pauses; click **Continue** to go on.

## Requests and failures

A permission request, question or plan from any Member appears above the group chat's composer, and can be answered there or in that Member's Chat. Several are answered one after another.

A Member that fails shows why, with **Retry**. The others are not disturbed.

**Stop All** interrupts every Member. Messages of yours that were waiting stay, and **Continue** delivers them.

In the sidebar, a group chat is one entry. It is Blocked while anyone needs you, Working while any Member works, with the names of those who do, and Done once your message is answered and everyone has finished.

## Closing

A group chat stays until its Pane is closed. Closing deletes what was said in the group; each Member's own conversation stays in its Agent's records and is listed under [Past conversations](/docs/using/chats/#past-conversations).

After the Server restarts, a group chat that was in the middle of something is paused, and goes on with **Continue**.

## From the command line

Members use the same commands as you do:

```bash
condr team send "The tests pass now"                # to the Leader
condr team send --to review "Look at auth/session.rs"
condr team status                                   # Members and what each is doing
condr team log                                      # what was said
condr team member add dev "Move the session check into auth/session.rs"
```

An Agent that started the group chat from outside receives what is answered to it in its own Pane. See [`condr team`](/docs/reference/cli/#team) for all commands and flags.

Members rarely need these commands, since their answers appear in the group by themselves. To let Claude Code run them without asking, add this rule to `.claude/settings.json`:

```json
{ "permissions": { "allow": ["Bash(condr team:*)"] } }
```
