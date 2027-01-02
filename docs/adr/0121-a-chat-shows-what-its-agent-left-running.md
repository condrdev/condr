# A Chat Shows What Its Agent Left Running and Stops One Alone

Status: accepted 2027-01-02. Amends ADR 0115, whose Chat knew of a command in the background only to keep its process, listed the subagents at work without a way to stop one, and kept the beginning of a long output.

An Agent starts a dev server or a watcher and goes on. In its own terminal the CLI lists such commands, shows what they print and stops them. In a Chat the step said at once that it was done, nothing told that the command still ran, and the only way to end it was to ask the Agent or close the Pane.

## Prior art

Read on 2027-01-02.

- **VS Code** lets the output go on in the tool's card after the answer, and takes a shell off its "Background Shells" at its end (microsoft/vscode#341700).
- **Claude Desktop** has a Background tasks pane: a click shows the output, and each can be stopped.
- **The Codex IDE extension** lists subagents above the composer, each opening its thread, with one button that stops them all.
- **Orca** has a strip over the composer with Stop on each row, and a row goes when its command ends (stablyai/orca#26780).
- **Termul** stops one subagent, at once on the desktop and after a question on the phone (#1686).

What the CLIs give, measured with Claude Code 2.1.358 and codex-cli 0.177.4:

- **Claude Code** sends `background_tasks_changed`, all of what runs each time, `task_started`, which names the call, and `task_notification` at the end. It answers `stop_task`, and `get_task_output` with the last 8 KiB and how long all of it is; it sends no output by itself. Its record says nothing of a command that was stopped.
- **Codex** goes on sending a command's output after the Turn. `thread/backgroundTerminals/list` and `…/terminate` are experimental, and a terminated command ends as failed with the code −1. A subagent ends with `turn/interrupt` on its thread.
- **The Agent Client Protocol** has neither a list nor a way to stop one.

## Decision

**A background task is its step.** What an Agent left running is a tool call whose end has not come, so it stays where it is in the conversation, Running, and its output goes on there. There is no second place for the output. In Claude Code these are commands, Monitors, MCP calls and workflows, as it lists them, but for those it marks `ambient`. In Codex it is a command once the Turn that started it is over and it still runs. A subagent keeps a list of its own.

**Two lists, one behaviour.** `ChatState.subagents` and `ChatState.background` hold a `RunningStep` each: the Entry, what the Agent calls it or else the command, and whether someone stops it. They stand under the to-dos, each with its count, in the card of a wide Pane and behind tags above the composer in a narrow one. A click on a row goes to its step and opens it, an earlier page loaded first where it is on one. A list nothing is left in is gone, and none is kept of what has ended: the step says how it went.

**■ stops that one and nothing else.** It is always there, not only under the pointer, and asks nothing, as interrupting does not. Once pressed it is grey until the CLI says that the task is over. Where the CLI refuses, or the task still runs after ten seconds, the button comes back and an error says so; unlike an interrupt that is not obeyed, this does not end the process, in which everything else would end too. Where the CLI cannot stop one, `ChatAbilities.stop_steps` is not set and there is no button. Stopping is a marker in the conversation with who did it, a person, a `condr` command and an Agent alike. `StopChatStep` is answered once the task is over.

**Nothing else stops them.** Interrupting a Turn ends the Turn. "Stop all" in a group chat interrupts the Members, and what one left running is in its own Chat.

**An Agent with only background tasks is Idle**, as before, and no notification is sent when one ends. A subagent keeps its Agent Working.

**A command's output keeps its end.** It is where a server says what it does and a build why it failed. Every command's is cut at its beginning beyond the 64 KiB a tool call may have, and says how long it was; Claude Code gives no more than 8 KiB of one in the background. Whatever else is cut keeps its beginning.

**Claude Code is asked for output only while someone looks.** Once a second while a Client has the Chat on screen, and once more at the end, so a Chat nobody watches costs nothing.

**They end with their process.** After a restart or the process's loss a step still open is closed as unknown, for nobody knows how it went. What was printed is not in the CLI's record, and Condr keeps none of its own.

**The `condr` command** has `condr agent background` for both lists and `condr agent stop` for one of them.

**On the phones** the same lists are in the drawer behind the tags over the composer. A row opens the step's page, and ■ is a button of its own, 44 pt and 48 dp, that asks nothing either.

`PROTOCOL_VERSION` stays `1`: an older Client does not read the lists, an older Server never sets them nor `stop_steps`.

## Considered

- **A pane or a page for background tasks.** It would show a second time what the conversation has.
- **A list of those that have ended.** It grows with every build, and each has its step.
- **Asking before stopping.** What was stopped can be started again with a sentence, and an interrupt does not ask.
- **Stopping them with the Turn.** Claude Code and Codex both leave them, and who interrupts an answer rarely means the dev server.
- **Ending the process where one does not stop.** It would end the Turn and every other task for the sake of one.
- **Stopping the process tree from Condr** for Agents on ACP. Condr would guess which process a step is.
- **How long each has run, in the list.** The step says it, and a second clock in the card draws the eye.

## Tests

`background` is recorded from the real Claude Code and Codex: a command that ends by itself and one that is stopped, both after their Turn. The adapters' replays cover the lists, the outputs and the record read again; Claude Code's also the list and the call it names coming in either order. The Chat's own tests cover who stopped, a refusal, a stop that comes to nothing in time, a process that is lost and output asked for only while the Chat is shown. A real Server's test stops one and sees the other go on, and the `condr` command's lists and stops. The GUI and both phones cover a row that leads to its step, on an earlier page too, and ■ for one alone.
