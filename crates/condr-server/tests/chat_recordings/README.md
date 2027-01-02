# Recordings of the agent CLIs a Chat drives

What the real `claude`, `codex app-server` and the Agents on the Agent Client Protocol said and were told, in scripted conversations with a fake model (ADR 0115, "Tests"). The adapters' tests read them, and `fake-agent` replays them; `tests/fake_agent/bin.rs` says how a test asks it to.

Made on macOS by `python3 script/chat-e2e/chat_e2e.py record`, with **Claude Code 2.1.358**, **Codex 0.177.4**, **OpenCode 2.6.7**, **Grok Build 1.0.120** (`suggestion` with 1.0.122), **Oh My Pi 19.9.1**, **Antigravity CLI 1.6.4**, **Qwen Code 0.34.0**, **Kimi Code 2.12.0**, **CodeBuddy Code 2.192.0**, **MiMo Code 0.1.18** and **MiniMax Code 0.9.3**. Never edit one by hand: change the scenario in that script, record again and review the difference. `chat_e2e.py check` compares today's CLIs with what is here.

## Files

- `<cli>/<scenario>.jsonl`, one line each for:
  - a frame: `{"ms": <since the start>, "to": "cli"|"condr", "frame": <the frame>}`
  - a process: `{"ms", "process": "start", "args"}` and `{"ms", "process": "exit", "code", "stderr"}`
- `<cli>/<scenario>.record/`, what the CLI kept of the conversation once its process had ended:
  - Claude: its file for the session, `<session>.jsonl`, and `<session>/subagents/`; in `resume` also `sessions/4242.json`, which exists only while the process runs
  - Codex: `answers.jsonl`, what a new process answers to `thread/list`, `thread/turns/list` and `thread/items/list`, each as `{"method", "params", "result"}`
  - on ACP: `answers.jsonl`, what a new process answers to `session/list` and `session/load`, the updates before the answer as `updates`, and `error` in the place of `result` where it refuses

Taken out or replaced:

- **Paths**: `/condr-chat/work` is the directory the CLI ran in, `/condr-chat/config` its `CLAUDE_CONFIG_DIR` or `CODEX_HOME`.
- **Ids** keep their form and end in `c0de` and eight digits, counted from the first in each scenario. The same id is the same number in the frames and the record.
- **Times** count from 2026-01-01T00:00:00Z. Process ids are 4242, ports 4000.
- **Lists** of models, commands, tools and Skills keep a few entries; `condr-test` is a Skill the script put there. Of what `config/read` answers only the model and the projects are left. Long texts are cut and say so. `api-request…` lines of Claude's record keep only their plain fields.

## Scenarios

The first message is `scenario <name>`; `scenario short` is a second Turn. Claude Code and Codex, unless one is named; ACP says which of the others are there too.

| Scenario | What happens |
| --- | --- |
| `answer`, `thinking`, `command`, `image` | an answer with Markdown and code; a thought; one command that works and one that fails; an image in the message |
| `edit` | a file written, then edited |
| `edit-permission` (Codex) | the same in a read-only sandbox, so it asks |
| `todo` | a to-do list, with the setting that turns it on, which Claude Code and Codex leave off |
| `permission-allow`, `permission-deny`, `permission-always` | allowed once; denied with a reason; allowed from now on, then used again. For Codex the reason is a steered message and "always" is this conversation |
| `permission-decline` (Codex) | denied without a reason |
| `permission-rule` (Codex) | "always" as a permanent rule |
| `question` | two questions, answered by choice, by several, or in own words |
| `question-message` (Codex) | a question that does not block |
| `plan` | Claude: sent back with a comment, then approved with edits accepted. Codex: a plan at the end of a Turn, then plan mode left and a message to go on |
| `interrupt-answer`, `interrupt-command`, `interrupt-permission` | interrupted while it writes, runs a command, or waits for permission |
| `steer`, `queued` | a second message into the Turn; one after it, for Claude with `priority: "later"` |
| `subagent`, `subagent-background` | one the Agent waits for; one it does not |
| `background` | two commands left running: one fails by itself, the other is read and stopped |
| `by-itself` | a Turn no message began: Claude's background command ends, Codex pursues a goal |
| `suggestion` (Claude) | two Turns, and after the second what its user may send next, which the first has none of |
| `review` (Codex) | `review/start` |
| `compact`, `clear` | compacted; a new conversation in the same process |
| `failed-overloaded`, `failed-quota`, `signed-out` | the model refuses; the quota is used up; no sign-in |
| `settings`, `commands` | model, effort and mode changed; the lists of models, commands and Skills, a Skill used |
| `modes` (Codex) | what each of the terminal's modes sets, a model with an effort, and plan mode, each in a `thread/settings/update` between Turns; then what a new process says is in use |
| `trust` (Codex) | a folder Codex does not know, trusted through `config/value/write`, and read again by a new process |
| `resume`, `cut` | ended while idle, or while a command runs, and resumed |
| `gone`, `held` (Codex) | a conversation the CLI does not have; one another process has |

The Agents on ACP have those of both but `steer`, `background`, `by-itself` and `failed-overloaded`, unless named here, and:

| Scenario | What happens |
| --- | --- |
| `file` | a file referred to with a `resource_link` |
| `busy` | a second prompt during a Turn, which each takes in its own way |
| `failed-key` (Antigravity, Qwen Code, Kimi Code, MiMo Code) | the model refuses the key; they try for minutes again after a used up quota, so they have no `failed-quota` |
| `permission-always` (not Antigravity) | it offers no "always" |
| `plan` (Grok Build, Oh My Pi) | sent back with a comment, then approved |
| `signed-out` (not OpenCode) | OpenCode has models that need no sign-in |
| `by-itself` (CodeBuddy Code) | a background command ends, which begins a Turn |
| `question` (not CodeBuddy Code, MiMo Code) | the one has the tool only for a client that declares an extension of its own, the other none over ACP |
| `suggestion` (Grok Build) | what its user may send next, which it says when asked. Qwen Code says it by itself, in most of its recordings |
| `trust` (Grok Build) | a folder with an `.mcp.json`, which it asks about |

## Easily missed

Claude Code:

- One message can bring two `result`s with no `idle` between them (`queued`, `subagent-background`). A background command is not waited for: `idle` comes, then `running` again (`by-itself`).
- A permission request may come before the `content_block_stop` and `message_stop` of the message that asked.
- A steered message is in the record as an `attachment` of type `queued_command`, its `uuid` as `source_uuid`, and not as a `user` line.
- After `/clear` the frames carry a new `session_id`; `new_conversation_id` is not it.
- After an interrupt, or with no sign-in, the process ends with code 1.

Codex:

- An interrupt or a steered message does not stop a running command. Its `item/completed` comes later, after `turn/completed`, with the ended Turn's id (`interrupt-command`, `steer`).
- The half of an answer written before an interrupt is in the deltas only: no `item/completed`, nothing in the record.
- The main thread is idle while its background subagent still works. The subagent's thread shares the connection (`subagent-background`).
- `item/fileChange/requestApproval` names no file: the diff is in the `item/started` before it.
- A failed Turn leaves the thread `systemError`, not `idle`.

On ACP, all of them:

- The prompt's return ends the Turn, and updates may still come after it: a title, usage, or work in the background.
- What `session/load` tells of a conversation is less than what was said at the time, and each CLI leaves out something else: the ids of messages, thoughts, images, a call that was interrupted, how a Turn ended.
- After a permission denied OpenCode, Grok Build and CodeBuddy Code end the Turn as `cancelled`, Antigravity, Qwen Code and MiMo Code as `end_turn`. Oh My Pi, Kimi Code and MiniMax Code go on.

OpenCode:

- A subagent always works in the background, and nothing says when it is done. A loaded conversation has no word of its work.

Grok Build:

- Messages have no `messageId`. Questions, plans, trust and what a subagent does come as methods of its own that begin with `_x.ai/`.
- An interrupted call gets no last status, and is missing from a loaded conversation.

Oh My Pi:

- A message has another `messageId` each time the conversation is loaded.
- What a background command came to arrives as a `user_message_chunk` nobody wrote (`subagent-background`).
- After `/compact` a loaded conversation has lost the messages from before it.

Antigravity:

- Its request ids are strings.
- A tool call is first told of as `pending`, `in_progress` or already `completed`, whichever it is when the CLI looks, so one run differs from the next; `check` takes them as the same.
- A model's refusal is an answer that begins with `⚠ agent executor error: `, and the Turn ends as if all had gone well (`failed-key`).
- A subagent's calls come under the main conversation; their ids begin with the subagent's own.
- The prompt returns only once every subagent and background command is done.

Qwen Code:

- It loads most tools only when asked, so a subagent starts with a call of `tool_search`, and the call that starts it is first told of as `tool_call` and only then as `agent`.
- A subagent's updates come under the main conversation and name the call that started it, in `_meta.parentToolCallId`. A loaded conversation has no word of them.
- What it says by itself, as that a background agent is done, is an answer marked `_meta.qwenDiscreteMessage`. A Turn of its own has no prompt that returns; `_qwencode/end_turn` ends it.
- `craft/drainMidTurnQueue` and `_qwencode/start_turn` are requests to the Client, which Condr refuses.
- Each piece of a message told again has a `segmentId` of its own; `sourceRecordIds` is what they share (`file`).
- A process ended with SIGTERM leaves the command it was running, which goes on writing (`cut`).

Kimi Code:

- A call begins with its tool's name as the title and then has another, "Running: …". While the model writes the input, that is the call's content, unfinished JSON at first; `rawInput` comes once it runs, after the permission request.
- A subagent's calls are told of only in their permission requests, with neither input nor name beside the title.
- What comes of a background subagent is a Turn nobody began, with no word of its end; its call ends only after the Turn that began it has (`subagent-background`).
- Stopped with SIGTERM as a command runs, it says that the call failed, with no result (`cut`).
- A file referred to is told again as a text of its own, its path (`file`).

CodeBuddy Code:

- It has no `sessionCapabilities`: a conversation goes on by `session/load` alone, and `session/list` is not there. One it does not have is no error but a new, empty one, of which nothing is told (`gone`).
- Its notes on an update are in `_meta`, by names that begin with `codebuddy.ai/`: the tool's name, the call a subagent's update belongs to, a command's exit code.
- What a background subagent did is told twice: as it happens, and once more in one go, marked `memberEvent`. The prompt returns only once it is done (`subagent-background`). It does not wait for a background command, whose end begins a Turn that an update of its own ends, `session_end` (`by-itself`).
- The end of a change replaces the call's content, its diff too, with a sentence (`edit`).
- A summary of a compaction is an answer marked `isCompactInternal`, told twice with the same `messageId` (`compact`).
- What the CLI wrote for a subagent comes back as a message of the person's that begins with `<teammate-message` once the conversation is loaded, and "Interrupted by user" as an answer (`interrupt-answer`).
- An image is told again as a `resource_link` whose `uri` is a bare path (`image`).
- Its process goes on once its input is closed.

MiMo Code:

- A prompt always returns `end_turn`: after an interrupt, a model that refused and with no sign-in too, and not a word says why. Only `usage.totalTokens` is 0 then, as it is after a permission denied (`interrupt-answer`, `failed-key`, `signed-out`).
- A call that is over is told again from its beginning, twice as a rule: `tool_call` with an empty `rawInput`, then its last update (`command`). After a process was ended, the call it cut short is told of in the next Turn (`cut`).
- A call begins with its tool's name as the title and ends with another.
- A request for permission names the call with an empty `rawInput`: the update before it has the command (`permission-allow`). For an edit, which asks only where the settings say so, it is a unified diff, and once that is allowed the CLI sends `fs/write_text_file`, which Condr refuses without harm.
- What a subagent says and does comes under the main conversation, and nothing marks it. The prompt returns once a background one is done too. A loaded conversation has the call alone (`subagent`, `subagent-background`).
- What the CLI wrote for the model comes back as pieces of the person's message whose `annotations.audience` is `assistant`. Of `/compact` there is nothing else (`compact`).
- One it does not have is an internal error with empty `data` (`gone`).

MiniMax Code:

- The model calls most tools from a program it writes, and both are told: the call of `run_code`, and one for each tool the program uses, with an id of its own (`command`). A result has the one's calls in `details.ptc`, and the other's program in `details.ptc_child`.
- A request for permission has an id of its own, `perm_…`, which no call has. Only the same `rawInput` tells which one it is for (`permission-allow`), and for a subagent's there is none.
- An edit's `oldText` and `newText` have the number of each line in front of it. The change as it is is in `rawOutput.details.patch` (`edit`).
- `locations` has only an absolute path. For a relative one the place is in the input alone, as `path` or `file_path`.
- `ask_user` ends at once, and the form comes after it (`question`). In a loaded conversation the answer is a message of the person's that begins with `<questionnaire-response>`.
- The mode is not among `configOptions`: `session/set_mode` changes it, from the next prompt on (`settings`). `permissionMode`, which is, holds for the whole process and has a category of its own.
- Of a subagent there is only what it came to, and a prompt returns once a background one is done, or a background command (`subagent-background`).
- `/compact` and its answer are not in the record (`compact`).
