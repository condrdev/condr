---
title: Chats
description: Using an Agent through a conversation interface instead of its terminal, answering its requests, queuing and editing messages, forking a conversation, continuing in the terminal and back, and past conversations
---

A Chat shows an Agent as a conversation instead of a terminal: messages, answers, commands with their output, and diffs, drawn by Condr. It starts the same official CLI through the structured protocol that CLI provides, so the conversation loop, tools, sign-in, models and conversation history stay with the CLI. The terminal remains the default, and a conversation can move from one to the other.

## Supported Agents

| Agent | Oldest version | Continuing in a terminal and back |
| :--- | :--- | :--- |
| Claude Code | 2.1.296 | Yes |
| Codex | 0.165 | Yes |
| OpenCode | 2.6.7 | No |
| Grok Build | 1.0.116 | Yes |
| Oh My Pi | 19.8.14 | No |
| Antigravity CLI | 1.6.4 | Yes |
| Qwen Code | 0.34.0 | No |
| Kimi Code | 2.11.1 | No |
| CodeBuddy Code | 2.192.0 | No |
| MiMo Code | 0.1.18 | No |
| MiniMax Code | 0.9.3 | No |
| Qoder CLI, Qoder CLI CN | 1.2.7 | No |

OpenCode 2 comes from its [own installer](https://opencode.ai/v2/install); the npm package `opencode-ai` is still 1.x, which a Chat does not support.

The CLI must be installed and signed in on the Device; Condr installs no CLI and handles no credentials. When a CLI is missing, signed out or too old, the Chat says so and offers **Open Terminal**. MiMo Code does not report that it is signed out; the Chat then says that it gave no answer. Run `mimo auth login` in a terminal.

## Starting a Chat

- **New Tab menu**: click **⌄** beside **+** and choose **Chat**, or press `Cmd + Shift + T` on macOS and `Alt + Shift + T` on Windows and Linux. **Search** has **New chat**.
- **Beside a Pane**: **Open Chat to the Right** in a Pane's menu starts the Chat in that Pane's directory. Everywhere else a Chat starts in the Workspace's Root Directory.
- **In a new terminal's place**: a terminal just opened has **Switch to Chat** in its Pane's header until something is typed in it. A Chat without a message has **Switch to Terminal**.
- **By default**: under **Settings › Terminal & Chat**, set **New tab opens** to **Chat** for **+**, its shortcut and the first Pane of a new Workspace or worktree.
- **Worktrees and Tasks**: **Create Worktree** and a Task's **Start** section offer **Terminal** or **Chat**. A Chat started on a Task receives the title and description as its first message.

A new Chat uses the Agent chosen last; choose another beside **+** in the text field. Agents missing from the Device are under **Unavailable** at the end of that menu. The first message fixes the Agent.

### Folder trust

Hooks and MCP servers configured in a folder run without asking. When a folder has not been trusted in that Agent, the Chat asks **Trust this folder?** before starting anything. **Trust** is recorded in the Agent's own configuration, so its terminal does not ask again; **Don't Trust** closes the Chat. Grok Build asks only when the folder has settings of its own or Hooks are installed. OpenCode, Oh My Pi, Qwen Code and MiniMax Code have no such question, in a terminal either; Qwen Code and MiniMax Code start a folder's MCP servers only after they have been approved in the terminal. Kimi Code does not ask in a Chat and leaves a folder's MCP servers off until the folder has been trusted in its terminal.

## Conversation

- **Steps**: while the Agent works, consecutive commands, reads, searches and thoughts share a row, which shows the one in progress; each edit and subagent has a row of its own. Click a row to list its steps, and a step to open its command and output in one frame, or its diff; long lines scroll sideways. All of it stays in the conversation when the turn ends, and the last answer shows how long the turn took and when it ended.
- **Images**: screenshots and other images the Agent reads or makes appear as thumbnails under their row, and the ones you send above your message. Click one to see it large, and press `←` or `→` for the others in the row. When there are more than fit on one line, the last thumbnail shows how many are left; click it to show them all.
- **Changed files**: a card after the answer lists the files the turn changed.
- **To-dos, subagents and background tasks**: shown beside the conversation in a wide Pane and above the text field in a narrow one. Background tasks are the commands the Agent left running, such as a dev server. Click a subagent or background task to go to its step and see its output as it comes.
- **Scrolling**: the view follows new content while it is at the bottom. After scrolling up, a button leads back down and indicates when the Agent is waiting for an answer.

## Requests

When an Agent asks before it acts, the Chat shows the request in full:

- **Permission**: the command or diff, with **Allow** and **Deny**. **Always allow**, where the Agent offers it, states the rule it creates, where the rule is kept and whether it applies in terminals too. A message sent while a permission request is waiting denies it, with that message as the reason.
- **Question**: one or several choices, or an answer in your own words.
- **Plan review**: the whole plan, with **Approve**, **Approve and accept edits** where the Agent has it, and **Keep planning**. A message sent while a plan is waiting is a comment on it.

A waiting Agent is Blocked and appears in **Needs you**, with a notification, like an Agent in a terminal. The first answer counts, whether it comes from the desktop app, the mobile app, the `condr` command or another Agent; the conversation shows who answered when it was not you.

## Messages

Press `Cmd + L` on macOS or `Ctrl + L` on Windows and Linux to go to the text field from anywhere in the Tab. The empty field shows the key at its right while the keyboard is elsewhere. In a terminal, `Ctrl + L` still clears the screen; see [Pane layout and navigation](/docs/reference/keybindings/#pane-layout-and-navigation).

- **Steering and queuing**: while the Agent works, `Enter` steers the current turn: the Agent reads the message at its next step. `Cmd + Enter` on macOS or `Ctrl + Enter` on Windows and Linux queues it for the next turn instead. **Default send** under **Settings › Terminal & Chat** swaps the two. Only Claude Code and Codex take a message in the middle of a turn; with the others it waits in the queue, as commands always do. Queued messages are listed above the text field, each with **Send now** and **Take back**. `↑` in an empty field takes back the last queued message, or recalls earlier ones.
- **Suggestions**: after a turn, Claude Code, Qwen Code and Grok Build may suggest your next message, which the empty text field shows in grey. Press `Tab` or `→`, or click the `Tab` key beside it, to write it into the field; nothing is sent until you press `Enter`. The CLI makes a suggestion with a model request of its own, which counts towards your usage. To have none, turn them off in the CLI, such as with `"promptSuggestionEnabled": false` in Claude Code's settings file or `prompt_suggestions = false` under `[ui]` in Grok Build's.
- **Interrupting**: while the Agent works, press `Esc` in the text field, as in the CLI's own terminal, or click **Interrupt**, which replaces the send button while the field is empty.
- **Stopping one task**: in Claude Code and Codex, click **■** beside a subagent or background task to stop it and nothing else. Interrupting the Agent leaves background tasks running; closing the Pane ends them.
- **Paused queue**: an interrupt, a failed turn or a Server restart pauses the queue without losing messages. **Continue** or a new message resumes it.
- **Commands**: type `/` to list the Agent's commands and Skills. `/clear` starts a new conversation in the same Pane, `/model` opens the list of models, and `/effort` and `/fast` the menu with the effort's slider and the switches. `/fast on` and `/effort ultracode` switch without the menu; `off` after them switches back.
- **Files**: type `@` to refer to a file or folder of the Workspace. Files that Git ignores are not listed.
- **Images and attachments**: paste, drop or add them with **+**. An image can be up to 16 MiB. Any other file is passed to the Agent as a path; on a remote Device it is first uploaded to `.condr/drops/`, as in a [file drop](/docs/using/terminal/#file-drop).

Model, effort and mode are at the bottom of the text field; the model's menu has a slider for the effort, which `←` and `→` move too. Under it are switches, where the Agent and the model have them; hover over one for what it does and costs:

- **Fast mode** answers sooner at a higher price, in Claude Code and Codex. Claude Code tells only at the end of a turn whether it was in effect. If it was not, the Chat says why, and switches it off unless the reason passes by itself, as a rate limit does. Condr never changes the model for it, and does not follow `fastMode` in Claude Code's settings file, which works only in a terminal.
- **Ultracode**, Claude Code's own, divides larger tasks among several Agents and uses more. It goes with any effort.

A new Chat otherwise follows the CLI's own settings, and a change applies to that Chat alone. It goes along when the Chat is forked or continues in a terminal. Whether MiniMax Code asks before it acts is not among them: it is `permissionMode` in `~/.minimax/config.yaml`, where `default` asks. The ring shows how much of the context is used; click it for the numbers and **Compact**.

### Editing a message

Hover over a message and click **Edit** to change it and send it again. Its text and images move to the text field, and everything from that message on is dimmed. `Esc` or **✕** cancels and brings back the draft that was there. `Esc` twice in an empty text field edits the last message; while the Agent works, the first `Esc` interrupts it.

Nothing changes until the edited message is sent. The Agent is then interrupted if it is working, and the conversation continues from the point before the original message; what followed is removed and cannot be brought back. To keep both versions, fork the conversation first.

- **Files are not restored.** Changes the Agent made after that message stay; the text field says so when there are any. Use Git to undo them.
- **Queued messages** stay and are sent after the edited one.
- **Running commands**: when the Agent left commands running after its turn, Condr lists them and asks before ending them.
- **Not editable**: commands such as `/compact`, and messages sent into a turn that was already running. In Claude Code, messages from before the last compaction cannot be edited either, but the conversation can be forked there.

### Forking a conversation

**Fork from here**, beside **Copy** under the last answer of a turn, opens a new Chat that begins with the conversation up to and including that answer. The original is not changed and can continue to work. The new Chat opens in a Tab of the same Workspace and works in the same folder; no worktree is created.

Editing and forking are available for Claude Code and Codex.

## Continuing in a terminal or a Chat

For the Agents that support it, **Continue in Terminal** in the Pane's menu carries a Chat's conversation on in a terminal, and **Continue in Chat** a terminal's in a Chat. The Pane keeps its place, name and pin.

- It is available while the Agent is idle and no request holds it up. A question or a plan that Codex leaves at the end of a turn does not prevent it.
- A Chat with queued messages stays a Chat until they are sent or taken back, since a terminal has no queue.
- When the Agent of a Chat left a command running after its turn, Condr lists it and asks before ending it.
- From a terminal, the Agent must have reported its session ID, which requires its [Hooks](/docs/using/agents/#state-sources-and-hooks). The terminal and its scrollback are closed; when other programs run in it, Condr lists them and asks first.
- When the other side does not start, the Pane gives the reason and offers to go back. The conversation is not affected.

A conversation is open in at most one Pane per Device. Opening one that is already open goes to its Pane.

## Past conversations

Choose **Past Conversations** in the **⌄** menu beside **+**, or in **Search**, to list the conversations the Agents have recorded for the current Workspace or the whole Device, including those started in a terminal outside Condr. Search covers titles, folders and branches, and for Claude Code and Codex the first message. CodeBuddy Code does not provide a list of its conversations, so none of them appear.

`Enter` opens a conversation in a Chat, and `Cmd + Enter` or `Ctrl + Enter` opens it in a terminal. When its folder no longer exists, as after a worktree is removed, Condr asks whether to continue in the current Workspace instead. OpenCode, Grok Build, Oh My Pi, Qwen Code, Kimi Code, MiMo Code, MiniMax Code and Qoder CLI open a conversation only in its own folder.

## Running and restarting

- **In the background**: the Server runs the Chat, so it continues with every window closed. Closing the Pane ends the Agent; the conversation stays in **Past Conversations**.
- **Idle Agents**: three hours after it last worked or you last opened its Chat, the Agent's process ends to free memory. Opening the Chat again, or sending a message, starts it and restores the conversation. Change the time, or choose **Never**, with **End idle Agents after** under **Settings › Agent integrations**; each Device has its own.
- **After a restart**: a Server restart does not resume a turn that was under way. The Chat shows that the turn was cut off and offers **Continue**.
- **History**: Condr reads the conversation from the CLI's own records and keeps no copy. A conversation the CLI has deleted cannot be shown; Claude Code deletes its records after 30 days by default.
- **Environment**: the Agent is started directly rather than from a Shell, with the same `CONDR_*` variables as in a terminal Pane. Variables that direnv or mise set on entering a directory are not present; use a terminal for projects that depend on them.

## Command line

`condr agent start --chat` starts a Chat, and `condr agent prompt`, `read`, `requests` and `answer` work with one from a script or another Agent. See [CLI reference](/docs/reference/cli/#chats).

## Related documents

- [Agent integrations](/docs/using/agents/): support levels, Agent states and Hooks
- [Mobile app](/docs/using/mobile/): Chats on iPhone and Android
- [Agent orchestration](/docs/using/automation/): controlling Agents with the `condr` command
