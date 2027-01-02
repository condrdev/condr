"""A model that costs nothing: Anthropic's Messages stream, OpenAI's Responses and Chat
Completions streams and the Gemini API's on one local port, for the real CLIs to talk to. What it answers is scripted by
the last `scenario <name>` in the prompt; each tool result moves the script one step on.
It is also the CLIs' HTTP proxy, and refuses every tunnel, so that nothing leaves the machine.
"""
import json
import re
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ANSWER = """# Sorting a list

Use the **built-in** sort, it is stable:

```rust
fn main() {
    let mut words = vec!["pear", "fig", "apple"];
    words.sort_by_key(|word| word.len());
    println!("{words:?}");
}
```

1. `sort_by_key` runs in *O(n log n)*.
2. See [the documentation](https://doc.rust-lang.org/std/).

| Method | Stable |
| --- | --- |
| `sort` | yes |
| `sort_unstable` | no |
"""
PLAN = "# Plan\n\n1. Create `plan.txt`\n2. Check it\n"
SUMMARY = "<analysis>Short.</analysis>\n<summary>The user asked for a short answer and got it.</summary>"


def say(text):
    return {"say": text}


def think(text):
    return {"think": text}


def tool(name, /, **arguments):
    return {"tool": name, "input": arguments}


def bash(command, description, **more):
    return tool("Bash", command=command, description=description, **more)


def run(command, **more):
    """Codex's current models call tools from JavaScript, in one custom tool named `exec`."""
    arguments = json.dumps({"cmd": command, "yield_time_ms": 30000, **more})
    return {"exec": f"const result = await tools.exec_command({arguments});\ntext(result.output);"}


def patch(text):
    return {"exec": f"text(await tools.apply_patch({json.dumps(text)}));"}


def escalated(command, **more):
    return run(command, sandbox_permissions="require_escalated", justification="May I create the directory?", **more)


def note(old, new):
    return f"*** Begin Patch\n*** Update File: note.txt\n@@\n one\n-{old}\n+{new}\n*** End Patch"


NEW_NOTE = "*** Begin Patch\n*** Add File: note.txt\n+one\n+two\n*** End Patch"
LONG = [say("word " * 1000)]
BOTH = {
    "answer": [[say(ANSWER)]],
    "short": [[say("Hello from the fake model.")]],
    "held": [[say("I have it.")]],
    "thinking": [[think("**Weighing it**\n\nThe user wants a short answer, so I keep it short."), say("Thought about it.")]],
    "interrupt-answer": [LONG],
    "image": [[say("It is red.")]],
}
CLAUDE = {
    **BOTH,
    "edit": [
        [say("I will write the note."), tool("Write", file_path="@CWD@/note.txt", content="one\ntwo\n")],
        [tool("Edit", file_path="@CWD@/note.txt", old_string="two", new_string="three")],
        [say("Edited `note.txt`.")],
    ],
    "command": [[bash("echo out", "Print a line")], [bash("ls missing", "List a file that is not there")], [say("The second one failed.")]],
    "permission-allow": [[bash("mkdir allowed", "Create allowed")], [say("Created.")]],
    "permission-deny": [[bash("mkdir denied", "Create denied")], [say("Then I leave it.")]],
    "permission-always": [[bash("mkdir -p always", "Create always")], [bash("mkdir -p always", "Create it again")], [say("Created twice.")]],
    "interrupt-permission": [[bash("mkdir never", "Create never")], [say("Created.")]],
    "question": [
        [tool("AskUserQuestion", questions=[
            {"question": "Which colour?", "header": "Colour", "multiSelect": False, "options": [{"label": "Red", "description": "Warm"}, {"label": "Blue", "description": "Cool"}]},
            {"question": "Which sizes?", "header": "Sizes", "multiSelect": True, "options": [{"label": "Small", "description": "S"}, {"label": "Large", "description": "L"}]},
        ])],
        [say("Noted.")],
    ],
    "plan": [[tool("Write", file_path="@PLAN@", content=PLAN)], [tool("ExitPlanMode")], [tool("ExitPlanMode")], [say("Starting on the plan.")]],
    "interrupt-command": [[bash("sleep 60", "Wait a minute")], [say("Waited.")]],
    "cut": [[bash("sleep 59.7", "Wait a minute")], [say("Waited.")]],
    "steer": [[bash("sleep 3; echo slept", "Wait")], [say("Done, with your note.")]],
    "queued": [[bash("sleep 3; echo slept", "Wait")], [say("The first is done.")]],
    "subagent": [[tool("Agent", description="Say hello", prompt="scenario subagent-work", subagent_type="general-purpose", run_in_background=False)], [say("The subagent is back.")]],
    "subagent-background": [[tool("Agent", description="Say hello", prompt="scenario subagent-work", subagent_type="general-purpose")], [say("It works in the background.")], [say("The background subagent is back.")]],
    "subagent-work": [[say("I look around."), bash("mkdir from-subagent", "Create from-subagent")], [think("Nearly there."), say("The subagent's report.")]],
    "background": [
        [bash("echo up; sleep 60", "Serve", run_in_background=True)], [bash("sleep 3; ls missing", "Check", run_in_background=True)], [say("Both run in the background.")],
        [say("The check failed.")],
    ],
    "by-itself": [[bash("sleep 2; echo built", "Build", run_in_background=True)], [say("It builds in the background.")], [say("The build is done.")]],
    "todo": [
        [tool("TaskCreate", subject="First step", description="Do the first step", activeForm="Doing the first step"), tool("TaskCreate", subject="Second step", description="Do the second step", activeForm="Doing the second step")],
        [tool("TaskUpdate", taskId="1", status="in_progress")],
        [tool("TaskUpdate", taskId="1", status="completed")],
        [say("One of two is done.")],
    ],
}
CODEX = {
    **BOTH,
    "edit": [[say("I will write the note."), patch(NEW_NOTE)], [patch(note("two", "three"))], [say("Edited `note.txt`.")]],
    "edit-permission": [[patch(NEW_NOTE)], [say("Created.")]],
    "command": [[run("echo out")], [run("ls missing")], [say("The second one failed.")]],
    "permission-allow": [[escalated("mkdir allowed")], [say("Created.")]],
    "permission-deny": [[escalated("mkdir denied")], [say("Then I leave it.")]],
    "permission-decline": [[escalated("mkdir denied")], [say("Then I leave it.")]],
    "permission-always": [[escalated("mkdir -p always")], [escalated("mkdir -p always")], [say("Created twice.")]],
    "permission-rule": [[escalated("mkdir -p rule", prefix_rule=["mkdir", "-p", "rule"])], [escalated("mkdir -p rule")], [say("Created twice.")]],
    "interrupt-permission": [[escalated("mkdir never")], [say("Created.")]],
    "question": [
        [{"exec": "text(await tools.message_user__request_user_input(" + json.dumps({"questions": [
            {"id": "colour", "header": "Colour", "question": "Which colour?", "options": [{"label": "Red", "description": "Warm"}, {"label": "Blue", "description": "Cool"}]},
            {"id": "size", "header": "Size", "question": "Which size?", "options": [{"label": "Small", "description": "S"}, {"label": "Large", "description": "L"}]},
        ]}) + "));"}],
        [say("Noted.")],
    ],
    "question-message": [[tool("request_user_input_async", questions=[{"title": "Which colour?", "options": ["Red", "Blue"]}])], [say("I go on meanwhile.")]],
    "plan": [[say(f"Here it is.\n\n<proposed_plan>\n{PLAN}</proposed_plan>\n")]],
    "plan-go": [[patch("*** Begin Patch\n*** Add File: plan.txt\n+done\n*** End Patch")], [say("The plan is carried out.")]],
    "interrupt-command": [[run("sleep 3; echo late")], [say("Waited.")]],
    "cut": [[run("sleep 59.7")], [say("Waited.")]],
    "steer": [[run("sleep 3; echo slept")], [say("Done, with your note.")]],
    "queued": [[run("sleep 1; echo slept")], [say("The first is done.")]],
    "subagent": [
        [tool("collaboration.spawn_agent", task_name="say_hello", message="scenario subagent-work", fork_turns="none")],
        [tool("collaboration.wait_agent", timeout_ms=30000)],
        [say("The subagent is back.")],
    ],
    "subagent-background": [[tool("collaboration.spawn_agent", task_name="say_hello", message="scenario subagent-work", fork_turns="none")], [say("It works in the background.")]],
    "subagent-work": [[say("I look around."), run("sleep 1; echo from the subagent")], [think("Nearly there."), say("The subagent's report.")]],
    "background": [[run("echo up; sleep 60", yield_time_ms=500)], [run("sleep 3; ls missing", yield_time_ms=500)], [say("Both run in the background.")]],
    "by-itself": [[say("I start on the goal.")], [say("I go on by myself.")], [{"exec": 'text(await tools.goals__update_goal({"status": "complete"}));'}], [say("The goal is reached.")]],
    "review": [[say(json.dumps({"findings": [{"title": "[P2] Say why", "body": "The new line needs a reason.", "confidence_score": 0.9, "priority": 2, "code_location": {"absolute_file_path": "@CWD@/base.txt", "line_range": {"start": 1, "end": 1}}}], "overall_correctness": "patch is correct", "overall_explanation": "Fine but for one thing.", "overall_confidence_score": 0.9}))]],
    "todo": [
        [{"exec": 'text(await tools.update_plan({"plan": [{"step": "First step", "status": "in_progress"}, {"step": "Second step", "status": "pending"}]}));'}],
        [{"exec": 'text(await tools.update_plan({"plan": [{"step": "First step", "status": "completed"}, {"step": "Second step", "status": "in_progress"}]}));'}],
        [say("One of two is done.")],
    ],
}


def acp(shell, write, edit, ask, todo, subagent, waits, background):
    """The scripts of the Agents on ACP, which differ in the names of their tools."""
    def command(line):
        return shell(line, "Run " + line.split()[0])
    return {
        **BOTH,
        "edit": [[say("I will write the note."), write("note.txt", "one\ntwo\n")], [edit("note.txt", "two", "three")], [say("Edited `note.txt`.")]],
        "command": [[command("echo out")], [command("ls missing")], [say("The second one failed.")]],
        "permission-allow": [[command("git init -q allowed")], [say("Created.")]],
        "permission-deny": [[command("git init -q denied")], [say("Then I leave it.")]],
        "permission-always": [[command("git init -q always")], [command("git init -q always")], [say("Created twice.")]],
        "interrupt-permission": [[command("git init -q never")], [say("Created.")]],
        "interrupt-command": [[command("sleep 60")], [say("Waited.")]],
        "cut": [[command("sleep 59.7")], [say("Waited.")]],
        "busy": [[command("sleep 3")], [say("The first is done.")]],
        "question": [[ask([("Which colour?", "Colour", False, [("Red", "Warm"), ("Blue", "Cool")]), ("Which sizes?", "Sizes", True, [("Small", "S"), ("Large", "L")])])], [say("Noted.")]],
        "todo": [
            [todo([("First step", "in_progress"), ("Second step", "pending")])],
            [todo([("First step", "completed"), ("Second step", "in_progress")])],
            [say("One of two is done.")],
        ],
        "subagent": [[subagent("Say hello", "scenario subagent-work", waits)], [say("The subagent is back.")]],
        "subagent-background": [[subagent("Say hello", "scenario subagent-work", background)], [say("It works in the background.")], [say("The background subagent is back.")]],
        "subagent-work": [[say("I look around."), command("echo from-subagent")], [think("Nearly there."), say("The subagent's report.")]],
    }


def options(pairs):
    return [{"label": label, "description": description} for label, description in pairs]


def form(question, name, several, pairs):
    kind = "checkbox" if several else "radio"
    choices = "".join(f'<label><input type="{kind}" name="{name}" value="{label}">{label}</label>' for label, _ in pairs)
    return f"<fieldset><legend>{question}</legend>{choices}</fieldset>"


def program(name, description, **arguments):
    return tool("run_code", code=f"const r = await tools.{name}(inputs); return r.output;", description=description, inputs=arguments)


ACP = {
    "opencode": acp(
        shell=lambda command, description: tool("shell", command=command),
        write=lambda path, content: tool("write", path=path, content=content),
        edit=lambda path, old, new: tool("edit", path=path, oldString=old, newString=new),
        ask=lambda questions: tool("question", questions=[{"question": text, "header": header, "multiple": several, "options": options(pairs)} for text, header, several, pairs in questions]),
        todo=lambda steps: tool("todowrite", todos=[{"content": text, "status": status, "priority": "medium"} for text, status in steps]),
        subagent=lambda title, prompt, how: tool("subagent", agent="general", description=title, prompt=prompt, **how),
        waits={}, background={"background": True},
    ),
    "grok": acp(
        shell=lambda command, description: tool("run_terminal_command", command=command, description=description),
        write=lambda path, content: tool("write", file_path=f"@CWD@/{path}", content=content),
        edit=lambda path, old, new: tool("search_replace", file_path=f"@CWD@/{path}", old_string=old, new_string=new),
        ask=lambda questions: tool("ask_user_question", questions=[{"question": text, "multi_select": several, "options": options(pairs)} for text, _, several, pairs in questions]),
        todo=lambda steps: tool("todo_write", merge=False, todos=[{"id": text.split()[0].lower(), "content": text, "status": status} for text, status in steps]),
        subagent=lambda title, prompt, how: tool("spawn_subagent", description=title, prompt=prompt, **how),
        waits={"background": False}, background={"background": True},
    ),
    "omp": acp(
        shell=lambda command, description: tool("_bash", command=command),
        write=lambda path, content: tool("_write", path=path, content=content),
        edit=lambda path, old, new: tool("_edit", input=f"@@:open {path}\n@@:find\n{old}\n@@:rep\n{new}\n"),
        ask=lambda questions: tool("_ask", html="<form>" + "".join(form(*question) for question in questions) + "</form>"),
        todo=lambda steps: tool("_todo", op="init", list=[{"phase": "Work", "items": [text for text, _ in steps]}]) if steps[0][1] == "in_progress" else tool("_todo", op="done", task=steps[0][0]),
        subagent=lambda title, prompt, how: tool("_task", context=title, tasks=[{"task": prompt, "solutionSpace": "one answer", "name": "SayHello"}]),
        waits={}, background={},
    ),
    "agy": acp(
        shell=lambda command, description: tool("run_command", CommandLine=command, toolSummary=description, WaitMsBeforeAsync=10000),
        write=lambda path, content: tool("write_file", Path=f"@CWD@/{path}", Content=content),
        edit=lambda path, old, new: tool("edit_file", Path=f"@CWD@/{path}", Target=old, Replacement=new),
        ask=lambda questions: tool("ask_question", questions=[{"question": text, "is_multi_select": several, "options": [label for label, _ in pairs]} for text, _, several, pairs in questions]),
        todo=lambda steps: tool("update_steps", steps=[{"title": text, "status": status.replace("completed", "done")} for text, status in steps]),
        subagent=lambda title, prompt, how: tool("invoke_subagent", TypeName="self", Role=title, Prompt=prompt),
        waits={}, background={},
    ),
    "qwen": acp(
        # It refuses to sleep without the remark.
        shell=lambda command, description: tool("run_shell_command", command=command + " # intentional-sleep: a test has to wait" * command.startswith("sleep"), description=description, is_background=False),
        write=lambda path, content: tool("write_file", file_path=f"@CWD@/{path}", content=content),
        edit=lambda path, old, new: tool("edit", file_path=f"@CWD@/{path}", old_string=old, new_string=new),
        ask=lambda questions: tool("ask_user_question", questions=[{"question": text, "header": header, "multiSelect": several, "options": options(pairs)} for text, header, several, pairs in questions]),
        todo=lambda steps: tool("todo_write", todos=[{"id": text.split()[0].lower(), "content": text, "status": status} for text, status in steps]),
        subagent=lambda title, prompt, how: tool("tool_call", name="agent", arguments={"subagent_type": "general-purpose", "description": title, "prompt": prompt, **how}),
        waits={"run_in_background": False}, background={"run_in_background": True},
    ),
    "kimi": acp(
        shell=lambda command, description: tool("Bash", command=command, description=description),
        write=lambda path, content: tool("Write", path=path, content=content),
        edit=lambda path, old, new: tool("Edit", path=path, old_string=old, new_string=new),
        ask=lambda questions: tool("AskUserQuestion", questions=[{"question": text, "header": header, "multi_select": several, "options": options(pairs)} for text, header, several, pairs in questions]),
        todo=lambda steps: tool("TodoList", todos=[{"title": text, "status": status.replace("completed", "done")} for text, status in steps]),
        subagent=lambda title, prompt, how: tool("Agent", description=title, prompt=prompt, **how),
        waits={}, background={"run_in_background": True},
    ),
    "codebuddy": acp(
        shell=lambda command, description: tool("Bash", command=command, description=description),
        write=lambda path, content: tool("Write", file_path=f"@CWD@/{path}", content=content),
        edit=lambda path, old, new: tool("Edit", file_path=f"@CWD@/{path}", old_string=old, new_string=new),
        ask=lambda questions: tool("AskUserQuestion", questions=[{"question": text, "header": header, "multiSelect": several, "options": options(pairs)} for text, header, several, pairs in questions]),
        todo=lambda steps: tool("TaskList"),
        subagent=lambda title, prompt, how: tool("Agent", description=title, prompt=prompt, subagent_type="general-purpose", **how),
        waits={"run_in_background": False}, background={"run_in_background": True},
    ),
    "mimo": acp(
        shell=lambda command, description: tool("bash", command=command, description=description),
        write=lambda path, content: tool("write", file_path=f"@CWD@/{path}", content=content),
        edit=lambda path, old, new: tool("edit", file_path=f"@CWD@/{path}", old_string=old, new_string=new),
        ask=lambda _: say("It has no tool to ask with."),
        todo=lambda steps: tool("task", operation={"action": "list"}),
        subagent=lambda title, prompt, how: tool("actor", operation={"action": how, "description": title, "prompt": prompt, "subagent_type": "general"}),
        waits="run", background="spawn",
    ),
    # It calls most tools from a program of its own.
    "mcode": acp(
        # `git init` it runs without asking.
        shell=lambda command, description: program("bash", description, command=f"sh -c '{command}'" if command.startswith("git init") else command),
        write=lambda path, content: program("write", "Write the note", path=path, content=content),
        edit=lambda path, old, new: program("edit", "Edit the note", file_path=f"@CWD@/{path}", old_string=old, new_string=new),
        ask=lambda questions: tool("ask_user", steps=[{"question": text, "header": header, "selectionMode": "multiple" if several else "single", "options": options(pairs)} for text, header, several, pairs in questions]),
        todo=lambda steps: program("todowrite", "Plan the steps", todos=[{"content": text, "status": status, "priority": "medium"} for text, status in steps]),
        subagent=lambda title, prompt, how: tool("task", description=title, prompt=prompt, agent_name="worker", **how),
        waits={"run_in_background": False}, background={"run_in_background": True},
    ),
}
ACP["omp"]["subagent"].insert(1, [tool("_wait")])
for scenario in ("subagent", "subagent-background"):
    ACP["qwen"][scenario].insert(0, [tool("tool_search", query="select:agent")])  # It offers that one only when asked.
ACP["codebuddy"]["todo"] = [
    [tool("TaskCreate", subject="First step", description="The first")], [tool("TaskCreate", subject="Second step", description="The second")],
    [tool("TaskUpdate", taskId="1", status="completed")], [tool("TaskUpdate", taskId="2", status="in_progress")], [say("One of two is done.")],
]
ACP["mimo"]["todo"] = [
    [tool("task", operation={"action": "create", "summary": "First step"})], [tool("task", operation={"action": "create", "summary": "Second step"})],
    [tool("task", operation={"action": "done", "id": "T1"})], [tool("task", operation={"action": "start", "id": "T2"})], [say("One of two is done.")],
]
ACP["codebuddy"]["by-itself"] = [[tool("Bash", command="sleep 2; echo built", description="Build", run_in_background=True)], [say("It builds in the background.")], [say("The build is done.")]]
ACP["grok"]["plan"] = [[tool("enter_plan_mode")], [tool("write", file_path="@PLAN@", content=PLAN)], [tool("exit_plan_mode")], [tool("exit_plan_mode")], [say("Starting on the plan.")]]
ACP["omp"]["plan"] = [[tool("_write", path="local://note-plan.md", content=PLAN)], [tool("_bash", command="propose note")], [tool("_bash", command="propose note")], [say("Starting on the plan.")]]
OPENCODE_1 = acp(
    shell=lambda command, description: tool("bash", command=command),
    write=lambda path, content: tool("write", filePath=f"@CWD@/{path}", content=content),
    edit=lambda path, old, new: tool("edit", filePath=f"@CWD@/{path}", oldString=old, newString=new),
    ask=lambda _: say("It has no tool to ask with."),
    todo=lambda steps: tool("todowrite", todos=[{"content": text, "status": status, "priority": "medium"} for text, status in steps]),
    subagent=lambda title, prompt, how: tool("task", subagent_type="general", description=title, prompt=prompt),
    waits={}, background={},
)
# Refused before any stream: HTTP status, body and headers.
RESET = int(time.time()) + 3600
CLAUDE_FAILS = {
    "failed-overloaded": (529, {"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}, {}),
    "failed-quota": (429, {"type": "error", "error": {"type": "rate_limit_error", "message": "This request would exceed your account's rate limit."}}, {
        "x-should-retry": "false",
        "anthropic-ratelimit-unified-status": "rejected",
        "anthropic-ratelimit-unified-reset": str(RESET),
        "anthropic-ratelimit-unified-representative-claim": "five_hour",
        "anthropic-ratelimit-unified-5h-status": "rejected",
        "anthropic-ratelimit-unified-5h-reset": str(RESET),
        "anthropic-ratelimit-unified-5h-utilization": "1.0",
    }),
    "failed-key": (401, {"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}}, {}),
}
CODEX_FAILS = {
    "failed-overloaded": (503, {"error": {"code": "server_is_overloaded", "message": "The server is overloaded."}}, {}),
    "failed-quota": (429, {"error": {"type": "usage_limit_reached", "message": "The usage limit has been reached", "plan_type": "plus", "resets_at": RESET}}, {}),
}
CHAT_FAILS = {
    "failed-quota": (429, {"error": {"type": "insufficient_quota", "code": "insufficient_quota", "message": "You exceeded your current quota."}}, {}),
    "failed-key": (401, {"error": {"type": "invalid_request_error", "code": "invalid_api_key", "message": "Incorrect API key provided."}}, {}),
}
# Antigravity tries again for two and a half minutes after a 429 or a 503.
GEMINI_FAILS = {"failed-key": (400, {"error": {"code": 400, "message": "API key not valid.", "status": "INVALID_ARGUMENT"}}, {})}


def scripted(messages, results):
    """The scenario the conversation is in, and how many tool results it has had since."""
    name, step = None, 0
    for text, is_result in messages:
        found = re.findall(r"scenario ([a-z-]+)", text)
        if is_result:
            step += 1
        elif found and found[-1] in results:
            name, step = found[-1], 0
    return name, step


def claude_messages(request):
    for message in request["messages"]:
        content = message["content"]
        for block in [{"type": "text", "text": content}] if isinstance(content, str) else content:
            if message["role"] == "user" and block["type"] in ("text", "tool_result"):
                # Work that comes back by itself is the next step too.
                back = re.search("<task-notification>|<background-result", block.get("text", ""))
                yield block.get("text", ""), back or block["type"] == "tool_result"


def gemini_messages(request):
    for content in request["contents"]:
        for part in content.get("parts", []):
            if "functionResponse" in part or content.get("role") != "model":
                yield part.get("text", ""), "functionResponse" in part


def chat_messages(request):
    for message in request["messages"]:
        content = message.get("content") or ""
        if message["role"] == "tool":
            yield "", True
        elif message["role"] == "user":
            for part in [{"text": content}] if isinstance(content, str) else content:
                yield part.get("text", ""), False


def codex_messages(request):
    before = None
    for item in request["input"]:
        if item.get("name") == "goal_objective":
            yield item["output"], False
        elif item.get("type", "").endswith("call_output"):
            yield "", True
        elif item.get("role") == "user" or item.get("type") == "agent_message":
            content = item["content"]
            for block in [{"text": content}] if isinstance(content, str) else content:
                text = block.get("text") or block.get("encrypted_content") or ""
                # Codex goes on with a goal by itself: the next step, but for the first time.
                yield text, 'source="goal"' in text and before != "goal_objective"
        before = item.get("name")


class Model(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def answer(self, status, body, headers={}):
        data = json.dumps(body).encode()
        self.send_response(status)
        for key, value in {"content-type": "application/json", "content-length": str(len(data)), **headers}.items():
            self.send_header(key, value)
        try:
            self.end_headers()
            self.wfile.write(data)
        except OSError:
            self.close_connection = True  # Some hang up as soon as they are refused.

    def do_CONNECT(self):
        self.server.refused.append(self.path)
        self.answer(403, {})
        self.close_connection = True

    def do_GET(self):
        self.answer(404, {"type": "error", "error": {"type": "not_found_error", "message": "not here"}})

    do_HEAD = do_GET

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))) or b"{}")
        if self.path.startswith("http"):  # Plain HTTP through the proxy.
            self.server.refused.append(self.path)
            return self.answer(403, {})
        self.server.requests.append(body)
        if "count_tokens" in self.path:
            self.answer(200, {"input_tokens": 100})
        elif "/v1/messages" in self.path:
            scripts = ACP.get(self.path.split("/")[1], CLAUDE)  # `/v1/messages` is Claude's.
            if scripts is ACP["opencode"] and any(tool["name"] == "bash" for tool in body.get("tools") or []):
                scripts = OPENCODE_1
            self.reply(body, list(claude_messages(body)), scripts, CLAUDE_FAILS, self.claude)
        elif "/models/" in self.path:  # The Gemini API, whose tools are one list or several.
            body["model"] = self.path.split("/models/")[1].split(":")[0]
            body["tools"] = [tool for group in body.get("tools") or [] for tool in group.get("functionDeclarations", [])]
            self.reply(body, list(gemini_messages(body)), ACP["agy"], GEMINI_FAILS, self.gemini)
        elif self.path.endswith("/chat/completions"):
            self.reply(body, list(chat_messages(body)), ACP[self.path.split("/")[1]], CHAT_FAILS, self.chat)
        elif self.path.endswith("/responses"):
            self.reply(body, list(codex_messages(body)), CODEX, CODEX_FAILS, self.codex)
        else:
            self.answer(404, {"error": {"message": "not here"}})

    def reply(self, body, messages, scripts, fails, stream):
        name, step = scripted(messages, {**scripts, **fails})
        if name in fails:
            return self.answer(*fails[name])
        script = scripts.get(name, BOTH["short"])
        blocks = script[step] if step < len(script) else [say("Nothing more to do.")]
        last = messages[-1][0] if messages else ""
        if scripts is not CLAUDE and scripts is not CODEX and len(body.get("tools") or []) < 2:
            blocks = [say("A short title")]
        if scripts is CLAUDE and not body.get("tools"):
            blocks = [say(json.dumps({"title": "A short title"}))]
        if "summary of the conversation" in last or "CONTEXT CHECKPOINT COMPACTION" in last:
            # Grok refuses a short one.
            blocks = [say(SUMMARY.replace("</summary>", " Nothing else was asked." * 40 + "</summary>") if scripts is ACP["grok"] else SUMMARY)]
        elif "<state_snapshot>" in last:  # Qwen Code's own mark.
            blocks = [say(SUMMARY.replace("summary>", "state_snapshot>"))]
        elif "## Objective" in last:  # OpenCode's own headings.
            blocks = [say("## Objective\n- Answer shortly\n\n## Work State\n### Completed\n- One answer\n")]
        whole = json.dumps(body)
        cwd = re.search(r"(?:[Ww]orking (?:in the )?[Dd]irectory: |<cwd>)((?:[^<\\]|\\\\)+)", whole)
        plan = re.findall(r"((?:/|[A-Z]:)[^\s\"`]*?(?:plans[/\\]+[\w-]+|[/\\]plan)\.md)", whole)
        text = json.dumps(blocks).replace("@CWD@", cwd.group(1).strip() if cwd else ".").replace("@PLAN@", plan[-1] if plan else "plan.md")
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("connection", "close")
        self.end_headers()
        self.close_connection = True
        try:
            stream(body, json.loads(text))
        except OSError:
            pass  # Interrupted: the CLI hung up.

    def event(self, kind, **data):
        self.wfile.write(f"event: {kind}\ndata: {json.dumps({'type': kind, **data})}\n\n".encode())
        self.wfile.flush()

    def pieces(self, text):
        for piece in re.findall(r".{1,24}", text, re.S):
            yield piece
            time.sleep(0.01)

    def claude(self, body, blocks):
        usage = {"input_tokens": 1000, "cache_read_input_tokens": 500, "cache_creation_input_tokens": 200, "output_tokens": 1}
        self.event("message_start", message={"id": f"msg_{uuid.uuid4().hex}", "type": "message", "role": "assistant", "model": body["model"], "content": [], "stop_reason": None, "stop_sequence": None, "usage": usage})
        for index, block in enumerate(blocks):
            if "say" in block:
                self.event("content_block_start", index=index, content_block={"type": "text", "text": ""})
                for piece in self.pieces(block["say"]):
                    self.event("content_block_delta", index=index, delta={"type": "text_delta", "text": piece})
            elif "think" in block:
                self.event("content_block_start", index=index, content_block={"type": "thinking", "thinking": "", "signature": ""})
                for piece in self.pieces(block["think"]):
                    self.event("content_block_delta", index=index, delta={"type": "thinking_delta", "thinking": piece})
                self.event("content_block_delta", index=index, delta={"type": "signature_delta", "signature": "ZmFrZQ=="})
            else:
                self.event("content_block_start", index=index, content_block={"type": "tool_use", "id": f"toolu_{uuid.uuid4().hex}", "name": block["tool"], "input": {}})
                for piece in self.pieces(json.dumps(block["input"])):
                    self.event("content_block_delta", index=index, delta={"type": "input_json_delta", "partial_json": piece})
            self.event("content_block_stop", index=index)
        self.event("message_delta", delta={"stop_reason": "tool_use" if "tool" in blocks[-1] else "end_turn", "stop_sequence": None}, usage={"output_tokens": 50})
        self.event("message_stop")

    def gemini(self, _body, blocks):
        def part(**part):
            self.wfile.write(f"data: {json.dumps({'candidates': [{'content': {'role': 'model', 'parts': [part]}, 'index': 0}], 'modelVersion': 'fake-model'})}\n\n".encode())
            self.wfile.flush()
        for block in blocks:
            if "tool" in block:
                part(functionCall={"id": uuid.uuid4().hex[:8], "name": block["tool"], "args": block["input"]}, thoughtSignature="ZmFrZQ==")
            for piece in self.pieces(block.get("say") or block.get("think") or ""):
                part(text=piece, **({"thought": True} if "think" in block else {}))
        usage = {"promptTokenCount": 1000, "cachedContentTokenCount": 400, "candidatesTokenCount": 50, "totalTokenCount": 1050}
        self.wfile.write(f"data: {json.dumps({'candidates': [{'content': {'role': 'model', 'parts': [{'text': ''}]}, 'finishReason': 'STOP', 'index': 0}], 'usageMetadata': usage, 'modelVersion': 'fake-model'})}\n\n".encode())

    def chat(self, body, blocks):
        def chunk(delta, reason=None, **more):
            data = {"id": ident, "object": "chat.completion.chunk", "created": 1, "model": body["model"], "choices": [{"index": 0, "delta": delta, "finish_reason": reason}], **more}
            self.wfile.write(f"data: {json.dumps(data)}\n\n".encode())
            self.wfile.flush()
        ident, calls = f"chatcmpl-{uuid.uuid4().hex}", 0
        chunk({"role": "assistant", "content": ""})
        for block in blocks:
            if "tool" in block:
                chunk({"tool_calls": [{"index": calls, "id": f"call_{uuid.uuid4().hex}", "type": "function", "function": {"name": block["tool"], "arguments": json.dumps(block["input"])}}]})
                calls += 1
            for piece in self.pieces(block.get("say") or block.get("think") or ""):
                chunk({"reasoning_content" if "think" in block else "content": piece})
        usage = {"prompt_tokens": 1000, "prompt_tokens_details": {"cached_tokens": 400}, "completion_tokens": 50, "total_tokens": 1050}
        chunk({}, "tool_calls" if calls else "stop", usage=usage)
        self.wfile.write(b"data: [DONE]\n\n")

    def codex(self, _body, blocks):
        response = f"resp_{uuid.uuid4().hex}"
        self.event("response.created", response={"id": response})
        final = "say" in blocks[-1]
        for index, block in enumerate(blocks):
            ident = uuid.uuid4().hex
            if "say" in block:
                item = {"type": "message", "role": "assistant", "id": f"msg_{ident}", "phase": "final_answer" if final else "commentary", "content": []}
                self.event("response.output_item.added", output_index=index, item=item)
                for piece in self.pieces(block["say"]):
                    self.event("response.output_text.delta", item_id=item["id"], output_index=index, content_index=0, delta=piece)
                item = {**item, "content": [{"type": "output_text", "text": block["say"]}]}
            elif "think" in block:
                item = {"type": "reasoning", "id": f"rs_{ident}", "summary": []}
                self.event("response.output_item.added", output_index=index, item=item)
                self.event("response.reasoning_summary_part.added", item_id=item["id"], output_index=index, summary_index=0)
                for piece in self.pieces(block["think"]):
                    self.event("response.reasoning_summary_text.delta", item_id=item["id"], output_index=index, summary_index=0, delta=piece)
                item = {**item, "summary": [{"type": "summary_text", "text": block["think"]}], "encrypted_content": "ZmFrZQ=="}
            elif "exec" in block:
                item = {"type": "custom_tool_call", "id": f"ctc_{ident}", "call_id": f"call_{ident}", "name": "exec", "input": block["exec"]}
            else:
                namespace, _, name = block["tool"].rpartition(".")
                item = {"type": "function_call", "id": f"fc_{ident}", "call_id": f"call_{ident}", "name": name, "arguments": json.dumps(block["input"]), **({"namespace": namespace} if namespace else {})}
            self.event("response.output_item.done", output_index=index, item=item)
        self.event("response.completed", response={"id": response, "usage": {"input_tokens": 1000, "input_tokens_details": {"cached_tokens": 400}, "output_tokens": 50, "output_tokens_details": {"reasoning_tokens": 10}, "total_tokens": 1050}})


def serve():
    """Starts it on a free port. `requests` holds what the CLIs asked, `refused` where else they tried to go."""
    server = ThreadingHTTPServer(("127.0.0.1", 0), Model)
    server.daemon_threads = True
    server.requests, server.refused = [], []
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server
