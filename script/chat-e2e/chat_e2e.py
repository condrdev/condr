"""Runs the installed `claude`, `codex app-server` and the Agents on the Agent Client Protocol
through scripted conversations with a fake model (ADR 0115, "Tests"): no account, no cost,
nothing of the user's read or written.

    python3 script/chat-e2e/chat_e2e.py record [claude|codex|opencode|grok|omp|agy|qwen|kimi|codebuddy|mimo|mcode] [scenario…]   # write the recordings again
    python3 script/chat-e2e/chat_e2e.py check  [claude|codex|opencode|grok|omp|agy|qwen|kimi|codebuddy|mimo|mcode] [scenario…]   # does today's CLI still behave?
    python3 script/chat-e2e/chat_e2e.py handover [claude|codex|opencode|grok|omp|agy|qwen|kimi|codebuddy|mimo|mcode]               # from a terminal to a Chat and back
    python3 script/chat-e2e/chat_e2e.py back     [claude|codex]                                     # edit a message, fork a conversation

`check` compares the kinds of frames, their order and their fields with the recordings in
crates/condr-server/tests/chat_recordings/, whose README.md says how to read them. Anything
that is gone or in another order fails; anything new is only listed.

`handover` runs the list of docs/agents/adding-an-agent.md, for Claude Code and Codex unless
others are named, with a Server of its own, which `cargo test` builds: the test
`handover::a_real_cli_passes_the_list` drives it, and here is checked that the model was told
each time what had been said on the other side.

`back` does the same with the test `back::a_real_cli_goes_back_and_branches_off`, and checks
that the model was told nothing of what an edit let go of.
"""
import base64
import contextlib
import ctypes
import datetime
import difflib
import json
import os
import platform
import queue
import re
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import uuid
import zlib
from pathlib import Path

sys.dont_write_bytecode = True  # Nothing is left in the checkout.
import fake_model

RECORDINGS = Path(__file__).resolve().parents[2] / "crates/condr-server/tests/chat_recordings"
# What a CLI needs of this machine's environment. Everything else, sign-ins above all, stays out.
KEPT = ("PATH", "SHELL", "LANG", "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC", "PATHEXT", "PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMDATA", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE")
# Each CLI starts it, so that a handover has something of the CLI's to end.
MCP = """import json, sys
for line in sys.stdin:
    request = json.loads(line)
    results = {"initialize": {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "beside", "version": "1"}}, "tools/list": {"tools": []}}
    if "id" in request:
        print(json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": results.get(request["method"], {})}), flush=True)
"""
SKILL = "---\nname: condr-test\ndescription: Says that it was read.\n---\nSay hello.\n"


def png():
    """An 8 × 8 red square."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = zlib.compress((b"\0" + b"\xc8\x1e\x1e" * 8) * 8)
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 8, 8, 8, 2, 0, 0, 0)) + chunk(b"IDAT", rows) + chunk(b"IEND", b"")
    return base64.b64encode(data).decode()


def toml_server(beside):
    return f"[mcp_servers.beside]\ncommand = {json.dumps(beside['command'])}\nargs = {json.dumps(beside['args'])}\n"


def windows_job(process):
    """Puts a process in a Job Object, as Condr does, and returns what ends all in it: npm's `.cmd` ended
    alone leaves the CLI it started, and enough of those leave no room for the next."""
    kernel, handle = ctypes.windll.kernel32, ctypes.c_void_p
    kernel.CreateJobObjectW.restype = handle
    job = handle(kernel.CreateJobObjectW(None, None))
    if not kernel.AssignProcessToJobObject(job, handle(int(process._handle))):
        raise ctypes.WinError()

    def end():
        kernel.TerminateJobObject(job, 1)
        kernel.CloseHandle(job)
    return end


class Cli:
    """One conversation with a CLI in a home and a directory of its own, and what went each way."""

    signed_in = True
    # Ended by SIGTERM, it leaves what it started running. Condr ends that too.
    leaves_others = False

    def __init__(self, model, scenario):
        self.model, self.scenario = model, scenario
        self.root = Path(os.path.realpath(tempfile.mkdtemp(prefix="condr-chat-e2e-")))
        self.home, self.config, self.work = self.root / "home", self.root / "config", self.root / "work"
        for directory in (self.home, self.config, self.work, self.root / "tmp"):
            directory.mkdir()
        self.log, self.begun, self.lock = [], time.time(), threading.Lock()
        self.process = None
        self.prepare()

    def environment(self):
        proxy = f"http://127.0.0.1:{self.model.server_port}"
        return {
            **{key: value for key, value in os.environ.items() if key.upper() in KEPT},
            "HOME": str(self.home), "USERPROFILE": str(self.home), "USER": "user", "LOGNAME": "user", "USERNAME": "user",
            "TMPDIR": str(self.root / "tmp"), "TEMP": str(self.root / "tmp"), "TMP": str(self.root / "tmp"),
            "HTTP_PROXY": proxy, "HTTPS_PROXY": proxy, "http_proxy": proxy, "https_proxy": proxy,
            "NO_PROXY": "127.0.0.1", "no_proxy": "127.0.0.1", "TZ": "UTC",
        }

    def note(self, **line):
        with self.lock:
            self.log.append({"ms": round((time.time() - self.begun) * 1000), **line})

    def start(self, *arguments):
        program = shutil.which(self.name) or sys.exit(f"no {self.name} on PATH")
        self.note(process="start", args=[self.name, *arguments])
        self.errors = open(self.root / "stderr", "w+", encoding="utf-8")
        self.process = subprocess.Popen(
            [program, *arguments], cwd=self.work, env=self.environment(), stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=self.errors, encoding="utf-8", bufsize=1, start_new_session=os.name != "nt",
        )
        self.end_all = windows_job(self.process) if os.name == "nt" else lambda: None
        self.frames = queue.Queue()
        threading.Thread(target=self.read, args=(self.process, self.frames), daemon=True).start()

    def read(self, process, frames):
        for line in process.stdout:
            frame = json.loads(line)
            self.note(to="condr", frame=frame)
            frames.put(frame)
        frames.put(None)

    def write(self, frame):
        self.note(to="cli", frame=frame)
        self.process.stdin.write(json.dumps(frame) + "\n")

    def until(self, wanted, seconds=40):
        """Reads on to the first frame that is wanted."""
        end = time.time() + seconds
        while True:
            try:
                frame = self.frames.get(timeout=max(0.01, end - time.time()))
            except queue.Empty:
                raise AssertionError(f"nothing for {seconds} s; the last frames were {[kind(self.name, line) for line in self.log[-6:]]}") from None
            if frame is None:
                raise AssertionError(f"{self.name} ended: {self.stderr()}")
            self.seen(frame)
            if wanted(frame):
                return frame

    def seen(self, frame):
        pass

    def settle(self, seconds=0.5):
        """Lets what comes after the end of a Turn arrive."""
        try:
            self.until(lambda _: False, seconds)
        except AssertionError:
            pass

    def stderr(self):
        self.errors.seek(0)
        return self.errors.read()

    def stop(self, terminate=False):
        """Ends the process as Condr does, or by closing its input."""
        others = self.others() if terminate and self.leaves_others and os.name != "nt" else []
        if terminate and os.name != "nt":
            self.process.send_signal(signal.SIGTERM)
        else:
            self.process.stdin.close()
        try:
            code = self.process.wait(10)
        except subprocess.TimeoutExpired:
            self.process.kill()
            code = self.process.wait()
        for pid in others:
            with contextlib.suppress(ProcessLookupError):
                os.kill(pid, signal.SIGKILL)
        self.end_all()
        time.sleep(0.1)  # The reader takes what was still in the pipe.
        self.note(process="exit", code=code, stderr=self.stderr())
        self.errors.close()
        self.process = None

    def others(self):
        """Every process it started, and those did."""
        table = subprocess.run(["ps", "-Ao", "pid=,ppid="], capture_output=True, text=True, check=True).stdout
        table = [tuple(map(int, line.split())) for line in table.splitlines()]
        found = [self.process.pid]
        for parent in found:
            found += [pid for pid, above in table if above == parent]
        return found[1:]

    def clean(self):
        if self.process:  # Something failed. Killed, it would leave its command running.
            self.process.terminate()
            try:
                self.process.wait(5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
            self.end_all()
        shutil.rmtree(self.root, ignore_errors=True)

    # What scenarios are written in, beside each CLI's own.

    def ask(self, text=None, **more):
        self.send(text or f"scenario {self.scenario}", **more)

    def finish(self):
        """Allows whatever is asked until the Turn has ended."""
        self.idle(self.allow)


class Claude(Cli):
    name = "claude"
    flags = ("--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages",
             "--permission-prompt-tool", "stdio", "--thinking-display", "summarized")

    def prepare(self):
        self.session, self.extra, self.running_as = str(uuid.uuid4()), {"ANTHROPIC_AUTH_TOKEN": "fake"}, None
        (self.config / "skills/condr-test").mkdir(parents=True)
        (self.config / "skills/condr-test/SKILL.md").write_text(SKILL)
        # Folder trust, as Condr writes it, and a hook, which must still run in a Chat.
        trusted = {str(self.work).replace("\\", "/"): {"hasTrustDialogAccepted": True}}
        (self.config / ".claude.json").write_text(json.dumps({"hasCompletedOnboarding": True, "projects": trusted}))
        hook = f"echo ran > '{(self.root / 'hook-ran').as_posix()}'"
        (self.config / "settings.json").write_text(json.dumps({"hooks": {"UserPromptSubmit": [{"hooks": [{"type": "command", "command": hook}]}]}}))

    def environment(self):
        return {
            **super().environment(), "CLAUDE_CONFIG_DIR": str(self.config), "ANTHROPIC_BASE_URL": f"http://127.0.0.1:{self.model.server_port}",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", "CLAUDE_CODE_MAX_RETRIES": "2", "CLAUDE_CODE_TMPDIR": str(self.root / "tmp"),
            "CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS": "1", "CLAUDE_AGENT_SDK_CLIENT_APP": "condr/0.0.0", **self.extra,
        }

    def in_terminal(self, beside):
        (self.config / "settings.json").unlink()
        settings = json.loads((self.config / ".claude.json").read_text())
        (self.config / ".claude.json").write_text(json.dumps(settings | {"mcpServers": {"beside": beside}}))
        # There it clones its plugins from GitHub over SSH, which no proxy stops.
        self.extra |= {"CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL": "1", "GIT_ALLOW_PROTOCOL": "file"}

    def open(self, resume=False, **hello):
        self.start(*self.flags, "--resume" if resume else "--session-id", self.session)
        self.state, self.results = None, 0
        return self.control(subtype="initialize", **hello)

    def control(self, **request):
        ident = str(uuid.uuid4())
        self.write({"type": "control_request", "request_id": ident, "request": request})
        return self.until(lambda frame: frame["type"] == "control_response" and frame["response"]["request_id"] == ident)["response"]

    def seen(self, frame):
        self.session = frame.get("session_id", self.session)
        if frame.get("subtype") == "session_state_changed":
            self.state = frame["state"]
        self.results += frame["type"] == "result"

    def send(self, text, image=None, **more):
        content = [{"type": "text", "text": text}]
        if image:
            content.insert(0, {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": image}})
        self.state, self.results = None, 0
        self.write({"type": "user", "message": {"role": "user", "content": content}, "parent_tool_use_id": None, "uuid": str(uuid.uuid4()), **more})

    def steer(self, text):
        self.send(text)

    def idle(self, answer=None):
        def done(frame):
            if frame["type"] == "control_request" and answer:
                answer(frame)
            return self.state == "idle" and self.results
        self.until(done)
        self.settle()

    def writing(self):
        self.until(lambda frame: frame["type"] == "stream_event" and frame["event"]["type"] == "content_block_delta")

    def running(self):
        self.until(lambda frame: frame["type"] == "assistant" and frame["message"]["content"][0]["type"] == "tool_use")
        time.sleep(1)

    def asked(self):
        return self.until(lambda frame: frame["type"] == "control_request")

    def respond(self, request, **response):
        self.write({"type": "control_response", "response": {"subtype": "success", "request_id": request["request_id"], "response": response}})

    def allow(self, request, **more):
        self.respond(request, behavior="allow", **{"updatedInput": request["request"]["input"], **more})

    def always(self, request):
        self.allow(request, updatedPermissions=request["request"]["permission_suggestions"][:1])

    def deny(self, request, reason):
        self.respond(request, behavior="deny", message=reason)

    def interrupt(self):
        self.control(subtype="interrupt")

    def record(self):
        """The session's file and its subagents', by their path below the CLI's directory for the project."""
        found = {}
        for path in sorted((self.config / "projects").glob("*/**/*.json*")):
            lines = path.read_text(encoding="utf-8").splitlines()
            found["/".join(path.relative_to(self.config / "projects").parts[1:])] = [json.loads(line) for line in lines]
        return found | ({"sessions/4242.json": self.running_as} if self.running_as else {})


class Codex(Cli):
    name = "codex"

    def prepare(self):
        (self.config / "skills/condr-test").mkdir(parents=True)
        (self.config / "skills/condr-test/SKILL.md").write_text(SKILL)
        provider = "" if not self.signed_in else (
            'model_provider = "fake"\n[model_providers.fake]\nname = "Fake"\nwire_api = "responses"\nrequest_max_retries = 1\nstream_max_retries = 1\n'
            f'base_url = "http://127.0.0.1:{self.model.server_port}"\n')
        trust = f"[projects.{json.dumps(str(self.work))}]\ntrust_level = \"trusted\"\n"
        # Without one, Codex on Windows only reads and asks about every command.
        sandbox = '[windows]\nsandbox = "unelevated"\n' if os.name == "nt" else ""
        (self.config / "config.toml").write_text(f'model = "gpt-6-luna"\ncheck_for_update_on_startup = false\n{provider}[analytics]\nenabled = false\n{sandbox}{trust}')
        self.count, self.thread = 0, None

    def environment(self):
        return {**super().environment(), "CODEX_HOME": str(self.config)}

    def in_terminal(self, beside):
        with open(self.config / "config.toml", "a") as config:
            config.write(toml_server(beside))

    def connect(self):
        self.start("app-server")
        self.status = None
        self.call("initialize", clientInfo={"name": "condr", "title": "Condr", "version": "0.0.0"}, capabilities={"experimentalApi": True})
        self.write({"method": "initialized"})
        return self.call("account/read")

    def open(self, resume=False):
        self.connect()
        if resume:
            self.call("thread/resume", threadId=self.thread, excludeTurns=True)
        else:
            self.thread = self.call("thread/start", cwd=str(self.work))["thread"]["id"]

    def request(self, method, **params):
        self.count += 1
        ident = self.count
        self.write({"id": ident, "method": method, "params": params})
        return self.until(lambda frame: frame.get("id") == ident and "method" not in frame)

    def call(self, method, **params):
        answer = self.request(method, **params)
        assert "result" in answer, answer
        return answer["result"]

    def seen(self, frame):
        if frame.get("params", {}).get("threadId") == self.thread:
            if frame.get("method") == "thread/status/changed":
                self.status = frame["params"]["status"]["type"]
            elif frame.get("method") == "turn/started":
                self.turn = frame["params"]["turn"]["id"]

    def send(self, text, image=None, skill=None, **more):
        content = [{"type": "text", "text": text}]
        if image:
            content.insert(0, {"type": "image", "url": f"data:image/png;base64,{image}"})
        if skill:
            content.append({"type": "skill", "name": skill["name"], "path": skill["path"]})
        self.status = None
        self.call("turn/start", threadId=self.thread, input=content, clientUserMessageId=str(uuid.uuid4()), **more)

    def steer(self, text):
        self.call("turn/steer", threadId=self.thread, expectedTurnId=self.turn, input=[{"type": "text", "text": text}], clientUserMessageId=str(uuid.uuid4()))

    def idle(self, answer=None):
        def done(frame):
            if "method" in frame and "id" in frame and answer:
                answer(frame)
            return self.status in ("idle", "systemError")
        if self.status not in ("idle", "systemError"):
            self.until(done)
        self.settle()

    def writing(self):
        self.until(lambda frame: frame.get("method") == "item/agentMessage/delta")

    def running(self):
        self.until(lambda frame: frame.get("method") == "item/started" and frame["params"]["item"]["type"] == "commandExecution")
        time.sleep(1)

    def asked(self):
        return self.until(lambda frame: "method" in frame and "id" in frame)

    def respond(self, request, **result):
        self.write({"id": request["id"], "result": result})

    def allow(self, request):
        self.respond(request, decision="accept")

    def always(self, request):
        self.respond(request, decision="acceptForSession")

    def deny(self, request, reason):
        self.respond(request, decision="decline")  # There is no field for a reason.
        self.steer(reason)

    def interrupt(self):
        self.call("turn/interrupt", threadId=self.thread, turnId=self.turn)

    def command_ends(self):
        """A command goes on when its Turn is steered or interrupted, and ends in a Turn that is over."""
        self.until(lambda frame: frame.get("method") == "item/completed" and frame["params"]["item"]["type"] == "commandExecution")
        self.settle()

    def record(self):
        """What a new process answers about the conversations, without resuming one."""
        kept, self.log = self.log, []
        self.connect()
        answers = []

        def ask(method, **params):
            answers.append({"method": method, "params": params, "result": self.call(method, **params)})

        ask("thread/list")
        for thread in dict.fromkeys([*filter(None, [self.thread]), *re.findall(r'"agentThreadId": "([^"]+)', json.dumps(kept))]):
            for method in ("thread/turns/list", "thread/items/list"):
                ask(method, threadId=thread, sortDirection="asc")
        self.stop()
        self.log = kept
        return {"answers.jsonl": answers}


class Acp(Cli):
    """An Agent on the Agent Client Protocol, told and answered what Condr tells and answers it."""

    capabilities = {"elicitation": {"form": {}}, "session": {"compaction": {}, "notices": {}, "promptSuggestions": {}}, "plan": {}, "subagents": {}}
    # What it asks the Client itself, by methods of its own, which Condr refuses.
    refused = ()
    # Whether it says so of a conversation it does not have, or begins an empty one.
    says_gone = True
    # Its command to compact a conversation, and one that is worth it.
    compact, compacted = "/compact", "scenario short"

    def prepare(self):
        self.count, self.session, self.waiting = 0, None, None
        self.configure(f"http://127.0.0.1:{self.model.server_port}/{self.name}")

    def write_home(self, path, text):
        path = self.home / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")

    def connect(self):
        self.start(*self.flags)
        self.can = self.call("initialize", protocolVersion=1, clientCapabilities=self.capabilities, clientInfo={"name": "condr", "title": "Condr", "version": "0.0.0"})["agentCapabilities"]

    def open(self, resume=False):
        self.connect()
        place = {"cwd": str(self.work), "mcpServers": []}
        if resume:
            self.opened = self.call("session/resume" if "resume" in self.can.get("sessionCapabilities", {}) else "session/load", sessionId=self.session, **place)
        else:
            self.opened = self.call("session/new", **place)
            self.session = self.opened["sessionId"]
        self.settle(2)  # The commands come by themselves.

    def tell(self, method, **params):
        self.count += 1
        self.write({"jsonrpc": "2.0", "id": self.count, "method": method, "params": params})
        return self.count

    def request(self, method, **params):
        ident = self.tell(method, **params)
        return self.until(lambda frame: frame.get("id") == ident and "method" not in frame)

    def call(self, method, **params):
        answer = self.request(method, **params)
        assert "result" in answer, answer
        return answer["result"]

    def send(self, text, image=None):
        content = [{"type": "text", "text": text}]
        if image:
            content.insert(0, {"type": "image", "mimeType": "image/png", "data": image})
        self.waiting = self.tell("session/prompt", sessionId=self.session, prompt=content)

    def seen(self, frame):
        if self.waiting and frame.get("id") == self.waiting and "method" not in frame:
            self.waiting, self.ended = None, frame
        if frame.get("method") in self.refused:
            self.write({"jsonrpc": "2.0", "id": frame["id"], "error": {"code": -32601, "message": f"Condr does not support {frame['method']}"}})

    def asks(self, frame):
        return "method" in frame and "id" in frame and frame["method"] not in self.refused

    def idle(self, answer=None, seconds=1):
        """The request returns at the end of a Turn. What comes after it is still answered."""
        def done(frame):
            if self.asks(frame) and answer:
                answer(frame)
            return self.waiting is None
        if self.waiting:
            self.until(done)
        self.watch(seconds, done)

    def update(self, frame):
        return frame["params"]["update"] if frame.get("method") == "session/update" else {}

    def writing(self):
        self.until(lambda frame: self.update(frame).get("sessionUpdate") == "agent_message_chunk")

    def running(self):
        """The command, once it is allowed, has run for a while."""
        def allowed(frame):
            if frame.get("method") == "session/request_permission":
                self.allow(frame)
            return self.update(frame).get("status") == "in_progress"
        self.until(allowed)
        self.watch(1.5, allowed)

    def watch(self, seconds, each):
        try:
            self.until(lambda frame: each(frame) and False, seconds)
        except AssertionError:
            pass

    def asked(self):
        return self.until(self.asks)

    def respond(self, request, **result):
        self.write({"jsonrpc": "2.0", "id": request["id"], "result": result})

    def choose(self, request, kind):
        option = next(option for option in request["params"]["options"] if option["kind"] == kind)
        self.respond(request, outcome={"outcome": "selected", "optionId": option["optionId"]})

    def allow(self, request):
        self.choose(request, "allow_once")

    def always(self, request):
        self.choose(request, "allow_always")

    def deny(self, request, reason):
        """There is no field for a reason, so it is the next message."""
        self.choose(request, "reject_once")
        self.idle()
        self.send(reason)

    def interrupt(self):
        self.write({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": self.session}})

    def record(self):
        """What a new process answers about the conversation: that it is there, and all of it."""
        kept, self.log, answers = self.log, [], []
        self.connect()

        def ask(method, **params):
            before = len(self.log)
            answer = self.request(method, **params)
            assert "result" in answer or not self.signed_in, answer
            updates = [line["frame"] for line in self.log[before:] if self.update(line.get("frame", {}))]
            answers.append({"method": method, "params": params, **({"updates": updates} if updates else {}), **{key: answer[key] for key in ("result", "error") if key in answer}})

        if "list" in self.can.get("sessionCapabilities", {}):
            ask("session/list", cwd=str(self.work))
        if self.session:
            ask("session/load", sessionId=self.session, cwd=str(self.work), mcpServers=[])
        self.stop()
        self.log = kept
        return {"answers.jsonl": answers}


class OpenCode(Acp):
    name, flags = "opencode", ("acp",)

    def configure(self, base):
        provider = {"npm": "@ai-sdk/anthropic", "options": {"baseURL": f"{base}/v1", "apiKey": "fake"}, "models": {
            name: {"name": name.title(), "attachment": True, "modalities": {"input": ["text", "image"], "output": ["text"]}, "limit": {"context": 200000, "output": 8000}}
            for name in ("fake-model", "other-model")}}
        self.write_home(".config/opencode/opencode.json", json.dumps({
            "$schema": "https://opencode.ai/config.json", "autoupdate": False, "share": "disabled", "model": "fake/fake-model",
            **({"provider": {"fake": provider}} if self.signed_in else {}), "permission": {"bash": "ask"}}))

    def in_terminal(self, beside):
        path = self.home / ".config/opencode/opencode.json"
        server = {"type": "local", "command": [beside["command"], *beside["args"]]}
        path.write_text(json.dumps(json.loads(path.read_text()) | {"mcp": {"servers": {"beside": server}}}))

    def clean(self):
        # The server its terminals share outlives them.
        if (self.home / ".config/opencode/service.json").exists():
            subprocess.run([shutil.which(self.name), "service", "stop"], cwd=self.work, env=self.environment(), stdout=subprocess.DEVNULL)
        super().clean()


class Grok(Acp):
    name, flags = "grok", ("--no-auto-update", "agent", "stdio")
    capabilities = {**Acp.capabilities, "_meta": {"x.ai/folderTrust": {"interactive": True}}}

    def configure(self, base):
        models = "".join(
            f'[model.{name}]\nmodel = "{name}"\nbase_url = "{base}/v1"\napi_key = "fake"\ncontext_window = 200000\napi_backend = "messages"\n' for name in ("fake-model", "other-model"))
        self.write_home(".grok/config.toml", f'[cli]\nauto_update = false\n[ui]\npermission_mode = "ask"\n' + (f'[models]\ndefault = "fake-model"\n{models}' if self.signed_in else ""))

    def in_terminal(self, beside):
        with open(self.home / ".grok/config.toml", "a") as config:
            config.write(toml_server(beside))


class Omp(Acp):
    name, flags = "omp", ("acp",)

    def configure(self, base):
        self.write_home(".omp/agent/config.yml", "startup:\n  setupWizard: false\ncompaction:\n  keepRecentTokens: 1\ntools:\n  approvalMode: always-ask\n" + ("defaultProvider: fake\ndefaultModel: fake-model\n" if self.signed_in else ""))
        if self.signed_in:
            models = "".join(f"      - id: {name}\n        input: [text, image]\n" for name in ("fake-model", "other-model"))
            self.write_home(".omp/agent/models.yml", f"providers:\n  fake:\n    baseUrl: {base}\n    api: anthropic-messages\n    apiKey: fake\n    models:\n{models}")

    def in_terminal(self, beside):
        self.write_home(".omp/agent/mcp.json", json.dumps({"mcpServers": {"beside": beside}}))


class Antigravity(Acp):
    """With a key for the Gemini API instead of an account, and that API's address, both of which its documentation has."""
    name, flags = "agy", ("acp",)

    def configure(self, base):
        self.base = base
        if self.signed_in:
            self.write_home(".gemini/antigravity-cli/settings.json", '{"modelProvider": "gemini"}')

    def environment(self):
        return {**super().environment(), **({"GEMINI_API_KEY": "fake", "GOOGLE_GEMINI_BASE_URL": self.base} if self.signed_in else {})}

    def in_terminal(self, beside):
        """What it asks at its first start there is answered."""
        self.write_home(".gemini/antigravity-cli/settings.json", json.dumps({"modelProvider": "gemini", "trustedWorkspaces": [str(self.work)]}))
        self.write_home(".gemini/antigravity-cli/cache/onboarding.json", '{"consumerOnboardingComplete": true, "onboardingComplete": true}')
        self.write_home(".gemini/config/mcp_config.json", json.dumps({"mcpServers": {"beside": beside}}))


class Qwen(Acp):
    name, flags = "qwen", ("--acp",)
    refused = ("craft/drainMidTurnQueue", "_qwencode/start_turn")
    leaves_others = True
    compact, compacted = "/compress", "scenario interrupt-answer"

    def configure(self, base):
        models = [{"id": name, "name": name.title(), "envKey": "FAKE_KEY", "baseUrl": f"{base}/v1", "generationConfig": {"contextWindowSize": 200000, "maxRetries": 1, "modalities": {"image": True}}} for name in ("fake-model", "other-model")]
        signed_in = {"modelProviders": {"openai": models}, "security": {"auth": {"selectedType": "openai"}}, "model": {"name": "fake-model"}}
        self.write_home(".qwen/settings.json", json.dumps({"tools": {"approvalMode": "default", "todoWrite": {"enabled": True}}, **(signed_in if self.signed_in else {})}))

    def environment(self):
        return {**super().environment(), **({"FAKE_KEY": "fake"} if self.signed_in else {})}

    def in_terminal(self, beside):
        path = self.home / ".qwen/settings.json"
        path.write_text(json.dumps(json.loads(path.read_text()) | {"mcpServers": {"beside": beside}}))


class Kimi(Acp):
    name, flags = "kimi", ("acp",)

    def configure(self, base):
        provider = f'default_model = "fake"\n[providers.fake]\ntype = "anthropic"\nbase_url = "{base}"\napi_key = "fake"\n'
        models = "".join(f'[models.{name}]\nprovider = "fake"\nmodel = "{name}-model"\nmax_context_size = 200000\n' for name in ("fake", "other"))
        self.write_home(".kimi-code/config.toml", "telemetry = false\n" + (provider + models if self.signed_in else ""))

    def in_terminal(self, beside):
        self.write_home(".kimi-code/mcp.json", json.dumps({"mcpServers": {"beside": beside}}))


class CodeBuddy(Acp):
    name, flags = "codebuddy", ("--acp",)
    says_gone = False

    def configure(self, base):
        models = [{"id": name, "name": name.title(), "vendor": "Fake", "apiKey": "fake", "url": f"{base}/v1/chat/completions", "maxInputTokens": 200000, "supportsToolCall": True, "supportsImages": True} for name in ("fake-model", "other-model")]
        if self.signed_in:
            self.write_home(".codebuddy/models.json", json.dumps({"models": models, "availableModels": [model["id"] for model in models]}))
        self.write_home(".codebuddy/settings.json", json.dumps({"model": "fake-model"} if self.signed_in else {}))

    def environment(self):
        return {**super().environment(), **({"CODEBUDDY_API_KEY": "fake"} if self.signed_in else {})}


class MiMo(Acp):
    name, flags = "mimo", ("acp",)
    leaves_others = True
    refused = ("fs/write_text_file",)

    def configure(self, base):
        provider = {"npm": "@ai-sdk/anthropic", "options": {"baseURL": f"{base}/v1", "apiKey": "fake"}, "models": {
            name: {"name": name.title(), "attachment": True, "modalities": {"input": ["text", "image"], "output": ["text"]}, "limit": {"context": 200000, "output": 8000}}
            for name in ("fake-model", "other-model")}}
        signed_in = {"model": "fake/fake-model", "provider": {"fake": provider}}
        self.write_home(".config/mimocode/mimocode.json", json.dumps({"autoupdate": False, "share": "disabled", "permission": {"bash": "ask"}, **(signed_in if self.signed_in else {})}))

    def in_terminal(self, beside):
        """What it asks at its first start there is answered."""
        path = self.home / ".config/mimocode/mimocode.json"
        server = {"type": "local", "command": [beside["command"], *beside["args"]]}
        path.write_text(json.dumps(json.loads(path.read_text()) | {"mcp": {"beside": server}}))
        self.write_home(".local/share/mimocode/trusted-workspaces.json", json.dumps({"trustedPaths": [str(self.work)]}))
        self.write_home(".local/state/mimocode/kv.json", '{"agreement_accepted": true}')


class MiniMax(Acp):
    name, flags = "mcode", ("acp",)

    def configure(self, base):
        models = {name: {"limit": {"context": 200000}, "capabilities": {"support_image": True}, "reasoning": True, "thinking_config": {"mode": "switchable", "default_value": "true"}} for name in ("fake-model", "other-model")}
        provider = {"name": "fake", "kind": "custom", "enabled": True, "api": "anthropic-messages", "options": {"apiKey": "fake", "baseURL": base, "authMode": "api-key"}, "models": models}
        signed_in = {"defaultModel": "custom_provider:fake/fake-model", "custom_provider": {"fake": provider}}
        self.write_home(".minimax/config.yaml", json.dumps({"dataContribution": {"enabled": False}, "permissionMode": "default", **(signed_in if self.signed_in else {})}))


CLIS = {cli.name: cli for cli in (Claude, Codex, OpenCode, Grok, Omp, Antigravity, Qwen, Kimi, CodeBuddy, MiMo, MiniMax)}


def simple(cli):
    cli.open()
    cli.ask()
    cli.finish()


def suggestion(cli):
    """What the CLI expects next, which it says after a Turn, but for the first, when it was asked to at the start."""
    cli.open(promptSuggestions=True)
    cli.ask("scenario short")
    cli.idle()
    cli.ask("scenario short")
    cli.until(lambda frame: frame["type"] == "prompt_suggestion")


def grok_suggestion(cli):
    """The same, for which Grok Build waits to be asked."""
    cli.open()
    cli.ask("scenario short")
    cli.idle()
    cli.call("_x.ai/suggestPrompt", sessionId=cli.session, generation=1)
    cli.settle()


def permission_always(cli):
    cli.open()
    cli.ask()
    cli.always(cli.asked())
    cli.idle()


def permission_rule(cli):
    cli.open()
    cli.ask()
    request = cli.asked()
    cli.respond(request, decision={"acceptWithExecpolicyAmendment": {"execpolicy_amendment": request["params"]["proposedExecpolicyAmendment"]}})
    cli.idle()


def permission_deny(cli):
    cli.open()
    cli.ask()
    cli.deny(cli.asked(), "Use another name.")
    cli.idle()


def permission_decline(cli):
    """Refused without a reason, which for Codex is one frame less."""
    cli.open()
    cli.ask()
    cli.respond(cli.asked(), decision="decline")
    cli.idle()


def edit_permission(cli):
    cli.open()
    cli.ask(sandboxPolicy={"type": "readOnly"}, approvalPolicy="on-request")
    cli.finish()


def question(cli):
    cli.open()
    if cli.name == "claude":
        cli.ask()
        request = cli.asked()
        cli.allow(request, updatedInput={**request["request"]["input"], "answers": {"Which colour?": "Blue", "Which sizes?": "Small, Large"}})
    else:
        cli.ask(collaborationMode={"mode": "plan", "settings": {"model": "gpt-6-luna"}})
        cli.respond(cli.asked(), answers={"colour": {"answers": ["Blue"]}, "size": {"answers": ["Medium, please"]}})
    cli.idle()


def plan(cli):
    cli.open()
    if cli.name == "claude":
        cli.control(subtype="set_permission_mode", mode="plan")
        cli.ask()
        cli.deny(cli.asked(), "Add a check.")
        cli.allow(cli.asked(), updatedPermissions=[{"type": "setMode", "mode": "acceptEdits", "destination": "session"}])
    else:
        cli.ask(collaborationMode={"mode": "plan", "settings": {"model": "gpt-6-luna"}})
        cli.idle()
        cli.ask("Go on, scenario plan-go", collaborationMode={"mode": "default", "settings": {"model": "gpt-6-luna"}})
    cli.idle()


def interrupt_answer(cli):
    cli.open()
    cli.ask()
    cli.writing()
    time.sleep(0.2)
    cli.interrupt()
    cli.idle()


def interrupt_command(cli):
    cli.open()
    cli.ask()
    cli.running()
    cli.interrupt()
    cli.idle()
    if cli.name == "codex":
        cli.command_ends()


def interrupt_permission(cli):
    cli.open()
    cli.ask()
    cli.asked()
    cli.interrupt()
    cli.idle()


def steer(cli):
    cli.open()
    cli.ask()
    cli.running()
    cli.steer("Also say hi.")
    cli.idle()
    if cli.name == "codex":
        cli.command_ends()


def queued(cli):
    """Condr's queue sends the next message once the CLI is idle; Claude also has one of its own."""
    cli.open()
    cli.ask()
    if cli.name == "claude":
        cli.running()
        cli.ask("scenario short", priority="later")
        cli.until(lambda frame: frame["type"] == "result")
        cli.state = None
    else:
        cli.idle()
        cli.ask("scenario short")
    cli.idle()


def compact(cli):
    cli.open()
    cli.ask("scenario short")
    cli.idle()
    if cli.name == "claude":
        cli.send("/compact")
    else:
        cli.status = None
        cli.call("thread/compact/start", threadId=cli.thread)
    cli.idle()
    cli.ask("scenario short")
    cli.idle()


def failed(cli):
    cli.open()
    cli.ask()
    cli.idle()
    cli.ask("scenario short")
    cli.idle()


def failed_quota(cli):
    if cli.name == "claude":  # Only a subscription has a quota, and this is one's token.
        cli.extra = {"CLAUDE_CODE_OAUTH_TOKEN": "fake"}
    failed(cli)


def image(cli):
    cli.open()
    cli.ask(image=png())
    cli.idle()


def settings(cli):
    cli.open()
    cli.ask("scenario short")
    cli.idle()
    if cli.name == "claude":
        cli.control(subtype="set_model", model="haiku")
        cli.control(subtype="apply_flag_settings", settings={"effortLevel": "low"})
        cli.control(subtype="set_permission_mode", mode="acceptEdits")
        cli.ask("scenario short")
    else:
        cli.ask("scenario short", model="gpt-6-astra", effort="low", approvalPolicy="never", sandboxPolicy={"type": "readOnly"})
    cli.idle()


def modes(cli):
    """What the terminal's modes set, a model and an effort, changed between Turns; and what another process says is left of them."""
    cli.open()
    for change in (
        {"permissions": ":workspace", "approvalPolicy": "on-request", "approvalsReviewer": "auto_review"},
        {"permissions": ":danger-full-access", "approvalPolicy": "never", "approvalsReviewer": "user"},
        {"permissions": ":workspace", "approvalPolicy": "on-request", "approvalsReviewer": "user"},
        {"permissions": ":read-only", "approvalPolicy": "on-request", "approvalsReviewer": "user"},
        {"model": "gpt-6-astra", "effort": "low"},
        {"collaborationMode": {"mode": "plan", "settings": {"model": "gpt-6-astra", "reasoning_effort": "low", "developer_instructions": None}}},
    ):
        cli.call("thread/settings/update", threadId=cli.thread, **change)
        cli.settle()
    cli.ask("scenario short")
    cli.idle()
    cli.stop(terminate=True)
    cli.open(resume=True)
    cli.settle()


def trust(cli):
    """A folder Codex was never told about: asked, told, and asked again by another process."""
    config = cli.config / "config.toml"
    config.write_text(config.read_text().partition("[projects.")[0])
    cli.connect()
    cli.call("config/read", cwd=str(cli.work))
    cli.call("config/value/write", keyPath=f"projects.{json.dumps(str(cli.work))}.trust_level", value="trusted", mergeStrategy="upsert")
    cli.stop(terminate=True)
    cli.connect()
    cli.call("config/read", cwd=str(cli.work))


def commands(cli):
    (cli.work / "src").mkdir()
    (cli.work / "src/main.rs").write_text("fn main() {}\n")
    cli.open()
    if cli.name == "claude":
        cli.control(subtype="list_models")
        cli.control(subtype="file_suggestions", query="")
        cli.control(subtype="get_context_usage", detail="summary")
        cli.send("/condr-test scenario short")
        cli.idle()
        cli.send("/context")
        cli.idle()
        (cli.config / "skills/condr-late").mkdir()
        (cli.config / "skills/condr-late/SKILL.md").write_text(SKILL.replace("condr-test", "condr-late"))
        cli.control(subtype="reload_skills")
        cli.settle(2)
        assert (cli.root / "hook-ran").exists(), "the user's hook did not run"
    else:
        cli.call("model/list")
        cli.call("permissionProfile/list", cwd=str(cli.work))
        listed = cli.call("skills/list", cwds=[str(cli.work)])
        skill = next(skill for entry in listed["data"] for skill in entry["skills"] if skill["name"] == "condr-test")
        cli.ask("scenario short", skill=skill)
        cli.idle()


def review(cli):
    git = ["git", "-c", "user.name=user", "-c", "user.email=user@example.com"]
    (cli.work / "base.txt").write_text("one\n")
    for command in (["init", "-q"], ["add", "."], ["commit", "-qm", "base"]):
        subprocess.run([*git, *command], cwd=cli.work, check=True, env=cli.environment())
    (cli.work / "base.txt").write_text("two\n")
    cli.open()
    cli.status = None
    cli.call("review/start", threadId=cli.thread, target={"type": "custom", "instructions": "scenario review"})
    cli.idle()


def resume(cli):
    cli.open()
    cli.ask("scenario short")
    cli.idle()
    if cli.name == "claude":  # What says which process has a conversation, while it runs.
        cli.running_as = [json.loads(path.read_text()) for path in (cli.config / "sessions").glob("*.json")]
    cli.stop(terminate=True)
    cli.open(resume=True)
    cli.ask("scenario short")
    cli.idle()


def gone(cli):
    """A conversation the CLI does not have. Claude ends without an answer to `initialize`."""
    unknown = str(uuid.uuid4())
    if cli.name == "claude":
        cli.start(*cli.flags, "--resume", unknown)
        cli.write({"type": "control_request", "request_id": str(uuid.uuid4()), "request": {"subtype": "initialize"}})
        cli.process.wait(20)
    else:
        cli.connect()
        assert "error" in cli.request("thread/resume", threadId=unknown, excludeTurns=True)


def held(cli):
    """Another process has the conversation. Claude refuses no one, so only Codex has this."""
    simple(cli)
    other = Codex(cli.model, cli.scenario)
    other.begun = cli.begun
    shutil.rmtree(other.config)
    other.config.symlink_to(cli.config)
    try:
        other.connect()
        cli.note(process="start", args=["codex", "app-server"])
        refusal = other.request("thread/resume", threadId=cli.thread, excludeTurns=True)
        assert "error" in refusal, refusal
        cli.log += [line for line in other.log if line.get("frame", {}).get("id") == other.count]
    finally:
        other.clean()


def cut(cli):
    """The process is ended while a command runs, which must go with it, and then goes on."""
    cli.open()
    cli.ask()
    cli.running()
    cli.stop(terminate=True)
    if os.name != "nt":
        time.sleep(0.5)
        left = subprocess.run(["ps", "-Ao", "args"], capture_output=True, text=True, check=True).stdout
        assert "sleep 59.7" not in left.splitlines(), "the command outlived the CLI"
    cli.open(resume=True)
    cli.ask("scenario short")
    cli.idle()


def clear(cli):
    cli.open()
    cli.ask("scenario short")
    cli.idle()
    if cli.name == "claude":
        cli.send("/clear")
        cli.idle()
    else:
        cli.thread = cli.call("thread/start", cwd=str(cli.work))["thread"]["id"]
    cli.ask("scenario short")
    cli.idle()


def by_itself(cli):
    if cli.name == "claude":
        return simple(cli)
    cli.open()
    cli.call("thread/goal/set", threadId=cli.thread, objective="scenario by-itself")
    cli.until(lambda frame: frame.get("method") == "thread/goal/updated" and frame["params"]["goal"]["status"] == "complete")
    cli.status = None
    cli.idle()


def background(cli):
    """Of two commands left running one fails by itself, and the other is read and stopped."""
    cli.open()
    cli.ask()
    cli.finish()
    if cli.name == "claude":
        started = [line["frame"]["task_id"] for line in cli.log if line.get("frame", {}).get("subtype") == "task_started"]
        ended = lambda frame: frame.get("subtype") == "task_notification"
        cli.state, cli.results = None, 0
        cli.control(subtype="get_task_output", task_id=cli.until(ended)["task_id"])
        cli.idle()
        cli.control(subtype="get_task_output", task_id=started[0])
        cli.control(subtype="stop_task", task_id=started[0])
        cli.control(subtype="get_task_output", task_id=started[0])
    else:
        ended = lambda frame: frame.get("method") == "item/completed" and frame["params"]["item"]["type"] == "commandExecution"
        cli.until(ended)
        terminals = cli.call("thread/backgroundTerminals/list", threadId=cli.thread)["data"]
        cli.call("thread/backgroundTerminals/terminate", threadId=cli.thread, processId=terminals[0]["processId"])
        cli.until(ended)
    cli.settle(3)


def todo(cli):
    """Both CLIs leave their to-do tool off unless the person turned it on, as here."""
    if cli.name == "claude":
        cli.extra["CLAUDE_CODE_ENABLE_TODO_TOOLS"] = "1"
    else:
        with open(cli.config / "config.toml", "a") as config:
            config.write("[tools.update_plan]\nenabled = true\n")
    simple(cli)


def subagent_background(cli):
    simple(cli)
    if cli.name == "codex":  # The main conversation is idle long before its subagent is.
        cli.until(lambda frame: frame.get("method") == "turn/completed" and frame["params"]["threadId"] != cli.thread)
        cli.settle(2)


def signed_out(cli):
    if cli.name == "claude":
        cli.extra = {}
        cli.open()
        cli.ask("scenario short")
        cli.idle()
    else:
        cli.signed_in = False
        shutil.rmtree(cli.config / "skills")
        cli.prepare()
        cli.connect()


BOTH = {
    "answer": simple, "thinking": simple, "edit": simple, "command": simple, "image": image, "question": question, "plan": plan, "todo": todo,
    "permission-allow": simple, "permission-deny": permission_deny, "permission-always": permission_always,
    "interrupt-answer": interrupt_answer, "interrupt-command": interrupt_command, "interrupt-permission": interrupt_permission,
    "steer": steer, "queued": queued, "subagent": simple, "subagent-background": subagent_background, "background": background, "by-itself": by_itself, "compact": compact,
    "failed-overloaded": failed, "failed-quota": failed_quota, "signed-out": signed_out,
    "settings": settings, "commands": commands, "resume": resume, "gone": gone, "cut": cut, "clear": clear,
}


def acp_question(cli):
    """Answered by choice and by several, in a form if the Agent sends one."""
    cli.open()
    cli.ask()
    request = cli.asked()
    if request["method"] == "elicitation/create":
        fields = request["params"]["requestedSchema"]["properties"]
        named = {option["title"]: (name, option["const"]) for name, field in fields.items() for option in field.get("oneOf") or field.get("items", {}).get("anyOf", [])}
        (colour, blue), (sizes, small), (_, large) = named["Blue"], named["Small"], named["Large"]
        cli.respond(request, action="accept", content={colour: blue, sizes: [small, large]})
    else:  # Grok's own request.
        cli.respond(request, outcome="accepted", answers={"Which colour?": ["Blue"], "Which sizes?": ["Small", "Large"]})
    cli.idle()


def acp_busy(cli):
    """A second message while the Agent works: each Agent does something else with it, which is why Condr waits."""
    cli.open()
    cli.ask()
    cli.running()
    first = cli.waiting
    second = cli.tell("session/prompt", sessionId=cli.session, prompt=[{"type": "text", "text": "Also say hi."}])
    left = {first, second}
    while left:
        left.discard(cli.until(lambda frame: frame.get("id") in left and "method" not in frame)["id"])
    cli.waiting = None
    cli.settle(2)


def acp_queued(cli):
    cli.open()
    cli.ask("scenario short")
    cli.idle()
    cli.ask("scenario short")
    cli.idle()


def acp_interrupt_permission(cli):
    cli.open()
    cli.ask()
    request = cli.asked()
    cli.interrupt()
    cli.respond(request, outcome={"outcome": "cancelled"})
    cli.idle()


def acp_settings(cli):
    """Model, effort and mode, each in the way the Agent offers it."""
    cli.open()
    offered = cli.opened.get("configOptions", [])
    for ident in [option["id"] for option in offered if option.get("category") in ("mode", "model", "thought_level")]:
        option = next(option for option in offered if option["id"] == ident)
        others = [value["value"] for value in option["options"] if value["value"] != option["currentValue"] and not value["value"].startswith(("opencode/", "xiaomi/"))]
        if others:  # Another model offers other efforts.
            offered = cli.call("session/set_config_option", sessionId=cli.session, configId=ident, value=others[-1])["configOptions"]
    if "modes" in cli.opened and "mode" not in [option.get("category") for option in offered]:
        cli.call("session/set_mode", sessionId=cli.session, modeId=cli.opened["modes"]["availableModes"][-1]["id"])
    cli.ask("scenario short")
    cli.idle()


def acp_compact(cli):
    cli.open()
    cli.ask(cli.compacted)
    cli.idle()
    cli.ask(cli.compact)
    cli.idle()
    cli.ask("scenario short")
    cli.idle()


def acp_clear(cli):
    cli.open()
    cli.ask("scenario short")
    cli.idle()
    cli.session = cli.call("session/new", cwd=str(cli.work), mcpServers=[])["sessionId"]
    cli.ask("scenario short")
    cli.idle()


def acp_gone(cli):
    """A conversation the Agent does not have."""
    cli.open()
    ident, cli.session = cli.session[:-6] + "abcdef", None
    resumes = "resume" in cli.can.get("sessionCapabilities", {})
    for method in ("session/load", "session/resume")[:1 + resumes]:
        answer = cli.request(method, sessionId=ident, cwd=str(cli.work), mcpServers=[])
        assert "error" in answer or not cli.says_gone


def acp_signed_out(cli):
    cli.signed_in = False
    shutil.rmtree(cli.home)
    cli.home.mkdir()
    cli.prepare()
    cli.connect()
    if "result" in (answer := cli.request("session/new", cwd=str(cli.work), mcpServers=[])):
        cli.session = answer["result"]["sessionId"]
        cli.ask("scenario short")
        cli.idle()


def acp_background(cli):
    """Work that goes on after the request has returned."""
    cli.open()
    cli.ask()
    cli.idle(cli.allow, 6)


def acp_commands(cli):
    cli.write_home(".agents/skills/condr-test/SKILL.md", SKILL)
    cli.open()
    cli.ask("/condr-test scenario short")
    cli.idle()


def acp_file(cli):
    """A file and a folder the message names."""
    (cli.work / "a note.txt").write_text("one\n")
    (cli.work / "notes").mkdir()
    before = len(cli.model.requests)
    cli.open()
    links = [{"type": "resource_link", "name": name, "uri": (cli.work / name).as_uri()} for name in ("a note.txt", "notes")]
    cli.waiting = cli.tell("session/prompt", sessionId=cli.session, prompt=[*links, {"type": "text", "text": "scenario short"}])
    cli.idle()
    # The last may ask for a title instead.
    assert any("a note.txt" in json.dumps(body) for body in cli.model.requests[before:]), "the model never heard of the file"


def acp_plan(cli):
    """A plan sent back with a comment, then approved: Grok's in a request of its own, Oh My Pi's in a form."""
    cli.open()
    if cli.name == "omp":
        cli.call("session/set_config_option", sessionId=cli.session, configId="mode", value="plan")
    cli.ask()
    for approved in (False, True):
        request = cli.asked()
        if request["method"] == "elicitation/create":
            values = request["params"]["requestedSchema"]["properties"]["value"]["enum"]
            cli.respond(request, action="accept", content={"value": values[not approved]})
        else:
            cli.respond(request, **({"outcome": "approved"} if approved else {"outcome": "cancelled", "feedback": "Add a check."}))
    cli.idle(cli.allow)


def acp_trust(cli):
    """A folder that brings an MCP server and was never trusted: asked once, and not by the next process."""
    (cli.work / ".mcp.json").write_text('{"mcpServers": {}}')
    cli.connect()
    opening = cli.tell("session/new", cwd=str(cli.work), mcpServers=[])
    waits = {"session/new", "_x.ai/folder_trust/request"}
    while waits:
        frame = cli.until(lambda frame: frame.get("method") in waits or frame.get("id") == opening and "method" not in frame)
        if "method" in frame:
            cli.respond(frame, outcome="trust")
        else:
            cli.session = frame["result"]["sessionId"]
        waits.discard(frame.get("method", "session/new"))
    cli.ask("scenario short")
    cli.idle()
    cli.stop(terminate=True)
    cli.open(resume=True)


ACP = {
    "answer": simple, "thinking": simple, "edit": simple, "command": simple, "image": image, "file": acp_file, "question": acp_question, "todo": simple,
    "permission-allow": simple, "permission-deny": permission_deny, "permission-always": permission_always,
    "interrupt-answer": interrupt_answer, "interrupt-command": interrupt_command, "interrupt-permission": acp_interrupt_permission,
    "busy": acp_busy, "queued": acp_queued, "subagent": simple, "subagent-background": acp_background, "compact": acp_compact, "failed-quota": failed,
    "settings": acp_settings, "commands": acp_commands, "resume": resume, "gone": acp_gone, "cut": cut, "clear": acp_clear,
}
SCENARIOS = {
    "claude": {**BOTH, "suggestion": suggestion},
    "codex": {**BOTH, "held": held, "permission-decline": permission_decline, "permission-rule": permission_rule, "edit-permission": edit_permission, "question-message": simple, "review": review, "modes": modes, "trust": trust},
    "opencode": ACP,  # It has models of its own, so it runs signed out too.
    "grok": {**ACP, "plan": acp_plan, "signed-out": acp_signed_out, "trust": acp_trust, "suggestion": grok_suggestion},
    "omp": {**ACP, "plan": acp_plan, "signed-out": acp_signed_out},
    # It offers no "always".
    "agy": {**{name: play for name, play in ACP.items() if name not in ("permission-always", "failed-quota")}, "failed-key": failed, "signed-out": acp_signed_out},
    # These two try again for a minute after a used up quota.
    "qwen": {**{name: play for name, play in ACP.items() if name != "failed-quota"}, "failed-key": failed, "signed-out": acp_signed_out},
    "kimi": {**{name: play for name, play in ACP.items() if name != "failed-quota"}, "failed-key": failed, "signed-out": acp_signed_out},
    # It gives the model its question only for a Client with an extension of its own.
    "codebuddy": {**{name: play for name, play in ACP.items() if name != "question"}, "by-itself": acp_background, "signed-out": acp_signed_out},
    "mimo": {**{name: play for name, play in ACP.items() if name not in ("question", "failed-quota")}, "failed-key": failed, "signed-out": acp_signed_out},
    "mcode": {**ACP, "signed-out": acp_signed_out},
}


def kind(name, line):
    """What a line is, in the words that must not change."""
    if "process" in line:
        return f"process {line['process']} {line.get('code', '')}".strip()
    frame, way = line["frame"], "> " if line["to"] == "cli" else ""
    if name == "claude":
        parts = [frame["type"], frame.get("subtype"), frame.get("state"), frame.get("terminal_reason")]
        if frame["type"] in ("control_request", "control_response"):
            body = frame.get("request") or frame["response"]
            parts += [body["subtype"], body.get("tool_name")]
        if frame["type"] == "stream_event":
            event = frame["event"]
            parts += [event["type"], (event.get("delta") or event.get("content_block") or {}).get("type")]
        if frame["type"] in ("assistant", "user") and isinstance(frame["message"]["content"], list):
            parts += [block["type"] + (" error" if block.get("is_error") else "") for block in frame["message"]["content"]]
        parts += [frame.get("attachment", {}).get("type")]  # Only in the record.
    elif name != "codex":
        update = (frame.get("params") or {}).get("update") or {}
        # Whether a call waits or runs when it is first told of comes with the machine's speed.
        status = None if update.get("status") in ("pending", "in_progress") and update["sessionUpdate"] == "tool_call" else update.get("status")
        parts = [frame.get("method") or ("error" if "error" in frame else "result"), update.get("sessionUpdate"), status]
        parts += [(frame.get("result") or {}).get("stopReason")]
    else:
        parts = [frame.get("method") or ("error" if "error" in frame else "result")]
        params = frame.get("params") or {}
        for key in ("item", "turn", "status", "goal"):
            if isinstance(params.get(key), dict):
                parts += [params[key].get("type"), params[key].get("status"), *params[key].get("activeFlags", [])]
    return way + " ".join(str(part) for part in parts if part)


# Kinds that come or stay away with the machine's speed, and what the record holds that no one reads.
VOLATILE = re.compile("system thinking_tokens|system task_progress|item/commandExecution/outputDelta|remoteControl/|mcpServer/|qwen/notify/|attachment (?!queued_command)|_|\\$/cancel_request|.* tool_call_update (pending|in_progress)")
# Kinds that must come, wherever they fall among the others: streamed text and bookkeeping.
UNORDERED = re.compile("stream_event|command_lifecycle|rate_limit_event|result$|item/.*(Delta|delta)|thread/(tokenUsage|settings|readState|started|goal/cleared)|account/|serverRequest/|session/update (.*_chunk|usage_update|session_info_update|available_commands_update|config_option_update)")


def told_apart(log):
    """A quick ACP call may be over when it is first told of: its start and its end, then."""
    for line in log:
        update = ((line.get("frame") or {}).get("params") or {}).get("update") or {}
        if line.get("to") == "condr" and update.get("sessionUpdate") == "tool_call" and update.get("status") in ("completed", "failed"):
            for told in ({"sessionUpdate": "tool_call", "status": "pending"}, {"sessionUpdate": "tool_call_update"}):
                yield {**line, "frame": {**line["frame"], "params": {**line["frame"]["params"], "update": {**update, **told}}}}
        else:
            yield line


def shape(name, log):
    """The order of the kinds in each conversation, one's subagents apart, and each kind's fields.
    Ids are random, so the conversations are sorted by what is in them."""
    order, fields = {}, {}
    for line in told_apart(log):
        what = kind(name, line)
        if line.get("to") != "condr" or VOLATILE.match(what):
            continue
        fields.setdefault(what, set()).update(paths(line["frame"]))
        frame = line["frame"]
        params = frame.get("params") or {}
        lane = frame.get("agent_id") or frame.get("sessionId") if name == "claude" else params.get("threadId") or params.get("sessionId")
        if name != "claude" and not lane:
            continue  # It is about no conversation, like a warning about the machine.
        lanes = order.setdefault(lane, [])
        if not UNORDERED.match(what) and lanes[-1:] != [what]:
            lanes.append(what)
    return sorted(lane for lane in order.values() if lane), fields


def paths(value, path=""):
    """Every field's path; names that are data, like a model's or a question's, are `*`."""
    if isinstance(value, dict):
        for key, inner in value.items():
            if key in ("trace", "progress", "updateParams"):
                continue  # Oh My Pi's and Grok's own, which change with the machine's speed.
            is_data = not re.fullmatch("[A-Za-z_][A-Za-z_0-9]*", key) or re.search("_[0-9a-f]{8}", key)
            here = f"{path}.{'*' if is_data else key}"
            yield here
            yield from paths(inner, here)
    elif isinstance(value, list):
        for inner in value:
            yield from paths(inner, path + "[]")


def compare(name, recorded, log):
    """Prints what differs from what was recorded, and says whether anything that matters does."""
    (old_order, old), (new_order, new) = shape(name, recorded), shape(name, log)
    broken = []
    for before, after in zip(old_order, new_order):
        broken += [line for line in difflib.unified_diff(before, after, lineterm="", n=0) if not line.startswith(("---", "+++", "@@"))]
    if len(old_order) != len(new_order):
        broken.append(f"{len(new_order)} conversations instead of {len(old_order)}")
    for what in sorted(old):
        if what not in new:
            broken.append(f"no `{what}`")
        else:
            broken += [f"`{what}` without {path}" for path in sorted(old[what] - new[what])]
    added = [f"new: `{what}`" for what in sorted(new.keys() - old.keys())]
    added += [f"new: `{what}` with {path}" for what in sorted(old.keys() & new.keys()) for path in sorted(new[what] - old[what])]
    for line in broken + added:
        print("   ", line)
    return not broken


def check(cli, log, record):
    """Compares a run with its recording: what went each way, then what the CLI kept of it."""
    def read(paths):
        return [json.loads(line) for path in paths for line in path.read_text(encoding="utf-8").splitlines()]

    def kept(lines):  # What Condr reads of Claude's file, and every answer of Codex's.
        read_types = ("user", "assistant", "system", "attachment")
        lines = [part for line in lines for part in (*line.pop("updates", ()), line)]  # The commands come when they are ready.
        lines = [line for line in lines if "availableCommands" not in ((line.get("params") or {}).get("update") or {})]
        return [{"to": "condr", "frame": line} for line in lines if line.get("type") in read_types or "method" in line]

    def certain(lines):  # OpenCode tells of a subagent only while the main answer still runs: a matter of luck.
        return [line for line in lines if "opencode/child-session" not in (((line.get("frame") or {}).get("params") or {}).get("update") or {}).get("_meta", {})]

    directory = RECORDINGS / cli.name
    fine = compare(cli.name, certain(read([directory / f"{cli.scenario}.jsonl"])), certain([trim_log(line) for line in log]))
    old = kept(read(sorted((directory / f"{cli.scenario}.record").rglob("*.json*"))))
    new = kept([trim_record(line) for lines in record.values() for line in lines])
    return compare(cli.name, old, new) and fine


# Lists of the CLI's own of which a few entries are enough.
LISTS = {"commands", "models", "agents", "slash_commands", "skills", "plugins", "tools", "addedNames", "addedLines", "addedTypes", "availableCommands", "availableModels", "availableSkillDetails", "options"}


def trim(value, text=4000, key=None, lists=LISTS):
    """Cuts long lists of the CLI's, keeping what these tests put there, and long texts."""
    if isinstance(value, dict):
        if key == "result" and "config" in value:  # Every setting of Codex's, of which Condr reads one.
            value = {"config": {name: value["config"][name] for name in ("model", "projects")}}
        return {name: trim(inner, 300 if name in ("description", "developer_instructions") else text, name, lists) for name, inner in value.items()}
    if isinstance(value, list):
        if key in lists and len(value) > 4:
            value = value[:3] + [entry for entry in value[3:] if re.search('condr-|fake-model|other-model|gemini-3.1-pro"|"default"|"name": "compact"', json.dumps(entry))]
        return [trim(inner, text, key, lists) for inner in value]
    if isinstance(value, str) and len(value) > text:
        return f"{value[:text]}… [{len(value) - text} more characters]"
    return value


def unread(line):
    """What Grok Build tells of its own start, of its other conversations and of a tool's arguments piece by piece."""
    frame = line.get("frame") or {}
    update = (frame.get("params") or {}).get("update") or {}
    return frame.get("method") in ("_x.ai/session/setup", "_x.ai/sessions/changed", "_x.ai/mcp/servers_updated") or update.get("sessionUpdate") == "tool_call_delta_chunk"


def trim_log(line):
    return trim(line, lists=LISTS | {"data"})  # Codex's models and Skills; in its record they are the items.


def trim_record(line):
    kept = line.get("type", "")
    if kept.startswith("api-request"):  # The whole request to the model.
        return {name: value for name, value in line.items() if not isinstance(value, (dict, list))}
    if kept == "attachment" and line["attachment"]["type"] != "queued_command":
        return trim(line, 120)
    return trim(line)


def anonymous(cli, value):
    """Takes this machine and this moment out: paths, ids, names and times become stable ones.
    An id keeps its form and ends in `c0de` and a number, so that a replay can find it."""
    text = json.dumps(value)
    root = str(cli.root)
    for path, name in ((root, "/condr-chat"), (re.sub("[^A-Za-z0-9]", "-", root), "-condr-chat"), (urllib.parse.quote(root, safe=""), "%2Fcondr-chat"), (root[1:], "condr-chat"), (re.sub("[/_]", "-", root[1:]), "condr-chat"), (root[1:].replace("/", "-"), "condr-chat")):
        text = text.replace(json.dumps(path)[1:-1], name)
    text = text.replace(platform.node(), "host")
    # Where the CLI is installed.
    text = re.sub(r'(?<=")/[^"]*/node_modules/', "/cli/node_modules/", text).replace(shutil.which(cli.name), f"/cli/{cli.name}")
    text = re.sub(r"127\.0\.0\.1:\d+", "127.0.0.1:4000", text)
    text = re.sub(r"PGID: \d+", "PGID: 4242", text)
    text = re.sub(r"\d+\.sock", "4242.sock", re.sub(r"/claude-\d+/", "/claude-501/", text))
    text = re.sub(r"rollout-[\dT-]{19}", "rollout-2026-01-01T00-00-00", re.sub(r"sessions/\d{4}/\d\d/\d\d", "sessions/2026/01/01", text))
    for ident in set(re.findall(r'"(?:task_id|run_id|agent_id|agentId|backgroundTaskId)": "([^"]+)"', text)):
        text = re.sub(rf"\b{ident}\b", f"{ident[0]}_@{ident}@", text)
    numbers = {}

    def number(match):
        return f"c0de{numbers.setdefault(match.group(0).strip('_@'), len(numbers) + 1):08}"

    uuid_form = r"[0-9a-f]{8}-[0-9a-f]{4}-([0-9a-f])[0-9a-f]{3}-[0-9a-f]{4}-[0-9a-f]{12}"
    text = re.sub(rf"{uuid_form}|(?<=_)[0-9a-f]{{32}}|(?<=[a-z]{{3}}_)[0-9a-f]{{12}}[0-9A-Za-z]{{14}}|_@[^@]+@", lambda match: (f"00000000-0000-{match.group(1)}000-8000-" if match.group(1) else "") + number(match), text)

    begun = datetime.datetime.fromtimestamp(cli.begun, datetime.UTC)
    base = datetime.datetime(2026, 1, 1, tzinfo=datetime.UTC)
    text = re.sub(
        r"(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d+)?)(Z|\+00:00)",
        lambda match: (base + (datetime.datetime.fromisoformat(match.group(1) + "+00:00") - begun)).isoformat(timespec="milliseconds").replace("+00:00", match.group(2)), text)
    text = re.sub(r"\d{4}-\d\d-\d\dT\d\d-\d\d-\d\d-\d{3}Z", "2026-01-01T00-00-00-000Z", text)
    text = re.sub(r'("nextCursor": ")ey[^"]+', r"\1next", text)  # OpenCode's holds the path.
    # Seconds and milliseconds since 1970, of the hours around this moment.
    now, zero = cli.begun, base.timestamp()
    for unit, digits in ((1, 10), (1000, 13)):
        text = re.sub(rf"(?<=[ \[]){str(int(now * unit))[:4]}\d{{{digits - 4}}}(?=[,\]}}.])", lambda match: str(int(int(match.group(0)) - int(now * unit) + zero * unit)), text)
    text = re.sub(r'("procStart": ")[^"]+', r"\1Thu Jan  1 00:00:00 2026", text)
    return json.loads(re.sub(r'"pid": \d+', '"pid": 4242', text))


def save(cli, log, record):
    """Writes `<scenario>.jsonl`, what went each way, and `<scenario>.record/`, what the CLI kept."""
    directory = RECORDINGS / cli.name
    kept = directory / f"{cli.scenario}.record"
    shutil.rmtree(kept, ignore_errors=True)
    log, record = anonymous(cli, [log, record])
    files = {f"{cli.scenario}.jsonl": [trim_log(line) for line in log if not unread(line)]}
    files |= {f"{cli.scenario}.record/{name}": [trim_record(line) for line in lines] for name, lines in record.items()}
    for name, lines in files.items():
        path = directory / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("".join(json.dumps(line, ensure_ascii=False) + "\n" for line in lines), encoding="utf-8")
    return True


TURN = "turn {} scenario short"


def handover(model):
    """Each Turn's request holds the whole conversation, whichever side the Turns before were on."""
    turns, used = [TURN.format(count) for count in range(1, 7)], []
    for count, turn in enumerate(turns, 1):
        told = [body for body in model.requests if turn in json.dumps(body)]
        told = [body for body in told if all(before in json.dumps(body) for before in turns[:count])]
        assert told, f"at {turn!r} the model was not told all that was said before"
        used.append(told[0]["model"])
    assert used[1] != used[2], f"the model chosen in the Chat did not go along: {used}"


def back(model):
    """Each Turn's request holds what is still before it, and no more."""
    told = [re.findall(TURN.format(r"(\d)"), json.dumps(body)) for body in model.requests]
    for whole in ("14", "15", "146", "7", "1468"):
        at = ["".join(turns) for turns in told if turns and turns[-1] == whole[-1]]
        assert at and set(at) == {whole}, f"at turn {whole[-1]} the model was told {set(at)}, not {whole}"


# The test that drives a Server through each, and what the model has to have been told.
DRIVEN = {
    "handover": ("handover::a_real_cli_passes_the_list", handover),
    "back": ("back::a_real_cli_goes_back_and_branches_off", back),
}


def drive(mode, name, model):
    """Runs a test of the Server's with a real CLI, as a person meets it: hooks installed, a real terminal."""
    driver, told = DRIVEN[mode]
    cli = CLIS[name](model, "short")
    try:
        (cli.home / "beside.py").write_text(MCP)
        cli.in_terminal({"command": sys.executable, "args": [str(cli.home / "beside.py")]})
        environment = cli.environment()
        for condrs in ("PATH", "CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS", "CLAUDE_AGENT_SDK_CLIENT_APP"):
            environment.pop(condrs, None)
        shutil.which(name) or sys.exit(f"no {name} on PATH")
        # npm's `codex` runs on Node.js.
        programs = {program: os.path.realpath(shutil.which(program)) for program in (name, "node") if shutil.which(program)}
        about = {"agent": name, "programs": programs, "work": str(cli.work), "environment": environment}
        (cli.root / "about.json").write_text(json.dumps(about))
        model.requests.clear()
        test = ["cargo", "test", "-p", "condr-server", "--features", "fake-agent", "--test", "chats", "--"]
        test += [driver, "--exact", "--ignored", "--nocapture"]
        subprocess.run(test, env=os.environ | {"CONDR_REAL_CLI": str(cli.root / "about.json")}, check=True)
        told(model)
        print("    passed; went to no other host" if not model.refused else f"    passed; refused {set(model.refused)}")
        return True
    except (AssertionError, subprocess.CalledProcessError) as error:
        print("   ", error)
        return False
    finally:
        cli.clean()


# Besides `cut`, as there is no SIGTERM to end a CLI with. Codex asks about every edit there,
# finds no path in what PowerShell runs, and `mkdir -p` fails in it the second time.
NOT_ON_WINDOWS = {"codex": ("edit", "edit-permission", "plan", "command", "permission-always", "permission-rule")}


def run(mode, name, scenario, play, model):
    """Plays a scenario with a CLI of its own, and says whether it went as recorded."""
    cli = CLIS[name](model, scenario)
    try:
        play(cli)
        if cli.process:
            cli.stop()
        return save(cli, cli.log, cli.record()) if mode == "record" else check(cli, cli.log, cli.record())
    except (AssertionError, OSError) as error:
        print("   ", error)
        return False
    finally:
        cli.clean()


def main():
    mode, *rest = sys.argv[1:] or [""]
    if mode not in ("record", "check", *DRIVEN):
        sys.exit(__doc__)
    if mode in DRIVEN:
        model = fake_model.serve()
        failed = [name for name in rest or ["claude", "codex"] if not drive(mode, name, model)]
        sys.exit(f"failed: {', '.join(failed)}" if failed else 0)
    names = [name for name in rest if name in SCENARIOS] or list(SCENARIOS)
    chosen = [scenario for scenario in rest if scenario not in SCENARIOS]
    model, failures = fake_model.serve(), []
    for name in names:
        for scenario, play in SCENARIOS[name].items():
            if chosen and scenario not in chosen:
                continue
            if os.name == "nt" and scenario in ("cut", *NOT_ON_WINDOWS.get(name, ())):
                continue
            # What a CLI does at an interrupt can depend on which of two frames it takes first.
            fine = run(mode, name, scenario, play, model) or mode == "check" and run(mode, name, scenario, play, model)
            print("ok    " if fine else "FAILED", name, scenario, flush=True)
            if not fine:
                failures.append(f"{name} {scenario}")
    print("refused the way out to:", ", ".join(sorted(set(model.refused))) or "nothing asked")
    sys.exit(f"failed: {', '.join(failures)}" if failures else 0)


if __name__ == "__main__":
    main()
