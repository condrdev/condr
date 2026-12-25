# Recordings of the agent CLIs a Chat drives

What the real `claude` and `codex app-server` said and were told, in scripted conversations with a fake model (ADR 0115, "Tests"). The adapters' tests read them, and `fake-agent` replays them; `tests/fake_agent/bin.rs` says how a test asks it to.

Made on macOS by `python3 script/chat-e2e/chat_e2e.py record`, with **Claude Code 2.1.358** and **Codex 0.177.4**. Never edit one by hand: change the scenario in that script, record again and review the difference. `chat_e2e.py check` compares today's CLIs with what is here.

## Files

- `<cli>/<scenario>.jsonl`, one line each for:
  - a frame: `{"ms": <since the start>, "to": "cli"|"condr", "frame": <the frame>}`
  - a process: `{"ms", "process": "start", "args"}` and `{"ms", "process": "exit", "code", "stderr"}`
- `<cli>/<scenario>.record/`, what the CLI kept of the conversation once its process had ended:
  - Claude: its file for the session, `<session>.jsonl`, and `<session>/subagents/`; in `resume` also `sessions/4242.json`, which exists only while the process runs
  - Codex: `answers.jsonl`, what a new process answers to `thread/list`, `thread/turns/list` and `thread/items/list`, each as `{"method", "params", "result"}`

Taken out or replaced:

- **Paths**: `/condr-chat/work` is the directory the CLI ran in, `/condr-chat/config` its `CLAUDE_CONFIG_DIR` or `CODEX_HOME`.
- **Ids** keep their form and end in `c0de` and eight digits, counted from the first in each scenario. The same id is the same number in the frames and the record.
- **Times** count from 2026-01-01T00:00:00Z. Process ids are 4242, ports 4000.
- **Lists** of models, commands, tools and Skills keep a few entries; `condr-test` is a Skill the script put there. Of what `config/read` answers only the model and the projects are left. Long texts are cut and say so. `api-request…` lines of Claude's record keep only their plain fields.

## Scenarios

The first message is `scenario <name>`; `scenario short` is a second Turn. Both CLIs, unless one is named.

| Scenario | What happens |
| --- | --- |
| `answer`, `thinking`, `command`, `image` | an answer with Markdown and code; a thought; one command that works and one that fails; an image in the message |
| `edit` | a file written, then edited |
| `edit-permission` (Codex) | the same in a read-only sandbox, so it asks |
| `todo` | a to-do list, with the setting that turns it on: both leave it off |
| `permission-allow`, `permission-deny`, `permission-always` | allowed once; denied with a reason; allowed from now on, then used again. For Codex the reason is a steered message and "always" is this conversation |
| `permission-decline` (Codex) | denied without a reason |
| `permission-rule` (Codex) | "always" as a permanent rule |
| `question` | two questions, answered by choice, by several, or in own words |
| `question-message` (Codex) | a question that does not block |
| `plan` | Claude: sent back with a comment, then approved with edits accepted. Codex: a plan at the end of a Turn, then plan mode left and a message to go on |
| `interrupt-answer`, `interrupt-command`, `interrupt-permission` | interrupted while it writes, runs a command, or waits for permission |
| `steer`, `queued` | a second message into the Turn; one after it, for Claude with `priority: "later"` |
| `subagent`, `subagent-background` | one the Agent waits for; one it does not |
| `by-itself` | a Turn no message began: Claude's background command ends, Codex pursues a goal |
| `review` (Codex) | `review/start` |
| `compact`, `clear` | compacted; a new conversation in the same process |
| `failed-overloaded`, `failed-quota`, `signed-out` | the model refuses; the quota is used up; no sign-in |
| `settings`, `commands` | model, effort and mode changed; the lists of models, commands and Skills, a Skill used |
| `modes` (Codex) | what each of the terminal's modes sets, a model with an effort, and plan mode, each in a `thread/settings/update` between Turns; then what a new process says is in use |
| `trust` (Codex) | a folder Codex does not know, trusted through `config/value/write`, and read again by a new process |
| `resume`, `cut` | ended while idle, or while a command runs, and resumed |
| `gone`, `held` (Codex) | a conversation the CLI does not have; one another process has |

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
