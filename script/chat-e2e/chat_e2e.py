"""Runs the installed `claude` and `codex app-server` through scripted conversations with a
fake model (ADR 0115, "Tests"): no account, no cost, nothing of the user's read or written.

    python3 script/chat-e2e/chat_e2e.py record [claude|codex] [scenario…]   # write the recordings again
    python3 script/chat-e2e/chat_e2e.py check  [claude|codex] [scenario…]   # does today's CLI still behave?
    python3 script/chat-e2e/chat_e2e.py switch [claude|codex]               # from a terminal to a Chat and back

`check` compares the kinds of frames, their order and their fields with the recordings in
crates/condr-server/tests/chat_recordings/, whose README.md says how to read them. Anything
that is gone or in another order fails; anything new is only listed.

`switch` runs the list of docs/agents/adding-an-agent.md with a Server of its own, which
`cargo test` builds: the test `switch::a_real_cli_passes_the_list` drives it, and here is
checked that the model was told each time what had been said on the other side.
"""
import base64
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
import uuid
import zlib
from pathlib import Path

sys.dont_write_bytecode = True  # Nothing is left in the checkout.
import fake_model

RECORDINGS = Path(__file__).resolve().parents[2] / "crates/condr-server/tests/chat_recordings"
# What a CLI needs of this machine's environment. Everything else, sign-ins above all, stays out.
KEPT = ("PATH", "SHELL", "LANG", "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC", "PATHEXT", "PROGRAMFILES", "PROGRAMFILES(X86)", "PROGRAMDATA", "NUMBER_OF_PROCESSORS", "PROCESSOR_ARCHITECTURE")
# Each CLI starts it, so that a switch has something of the CLI's to end.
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


class Cli:
    """One conversation with a CLI in a home and a directory of its own, and what went each way."""

    signed_in = True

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
        if terminate and os.name != "nt":
            self.process.send_signal(signal.SIGTERM)
        else:
            self.process.stdin.close()
        try:
            code = self.process.wait(10)
        except subprocess.TimeoutExpired:
            self.process.kill()
            code = self.process.wait()
        time.sleep(0.1)  # The reader takes what was still in the pipe.
        self.note(process="exit", code=code, stderr=self.stderr())
        self.errors.close()
        self.process = None

    def clean(self):
        if self.process:  # Something failed. Killed, it would leave its command running.
            self.process.terminate()
            try:
                self.process.wait(5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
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

    def open(self, resume=False):
        self.start(*self.flags, "--resume" if resume else "--session-id", self.session)
        self.state, self.results = None, 0
        return self.control(subtype="initialize")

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
        (self.config / "config.toml").write_text(f'model = "gpt-6-luna"\ncheck_for_update_on_startup = false\n{provider}[analytics]\nenabled = false\n{trust}')
        self.count, self.thread = 0, None

    def environment(self):
        return {**super().environment(), "CODEX_HOME": str(self.config)}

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


def simple(cli):
    cli.open()
    cli.ask()
    cli.finish()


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
    "steer": steer, "queued": queued, "subagent": simple, "subagent-background": subagent_background, "by-itself": by_itself, "compact": compact,
    "failed-overloaded": failed, "failed-quota": failed_quota, "signed-out": signed_out,
    "settings": settings, "commands": commands, "resume": resume, "gone": gone, "cut": cut, "clear": clear,
}
SCENARIOS = {"claude": BOTH, "codex": {**BOTH, "held": held, "permission-decline": permission_decline, "permission-rule": permission_rule, "edit-permission": edit_permission, "question-message": simple, "review": review, "modes": modes, "trust": trust}}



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
    else:
        parts = [frame.get("method") or ("error" if "error" in frame else "result")]
        params = frame.get("params") or {}
        for key in ("item", "turn", "status", "goal"):
            if isinstance(params.get(key), dict):
                parts += [params[key].get("type"), params[key].get("status"), *params[key].get("activeFlags", [])]
    return way + " ".join(str(part) for part in parts if part)


# Kinds that come or stay away with the machine's speed, and what the record holds that no one reads.
VOLATILE = re.compile("system thinking_tokens|system task_progress|item/commandExecution/outputDelta|remoteControl/|mcpServer/|attachment (?!queued_command)")
# Kinds that must come, wherever they fall among the others: streamed text and bookkeeping.
UNORDERED = re.compile("stream_event|command_lifecycle|rate_limit_event|result$|item/.*(Delta|delta)|thread/(tokenUsage|settings|readState|started|goal/cleared)|account/|serverRequest/")


def shape(name, log):
    """The order of the kinds in each conversation, one's subagents apart, and each kind's fields.
    Ids are random, so the conversations are sorted by what is in them."""
    order, fields = {}, {}
    for line in log:
        what = kind(name, line)
        if line.get("to") != "condr" or VOLATILE.match(what):
            continue
        fields.setdefault(what, set()).update(paths(line["frame"]))
        frame = line["frame"]
        lane = frame.get("agent_id") or frame.get("sessionId") if name == "claude" else (frame.get("params") or {}).get("threadId")
        if name == "codex" and not lane:
            continue  # It is about no conversation, like a warning about the machine.
        lanes = order.setdefault(lane, [])
        if not UNORDERED.match(what) and lanes[-1:] != [what]:
            lanes.append(what)
    return sorted(lane for lane in order.values() if lane), fields


def paths(value, path=""):
    """Every field's path; names that are data, like a model's or a question's, are `*`."""
    if isinstance(value, dict):
        for key, inner in value.items():
            here = f"{path}.{key if re.fullmatch('[A-Za-z_][A-Za-z_0-9]*', key) else '*'}"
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
        return [{"to": "condr", "frame": line} for line in lines if line.get("type") in read_types or "method" in line]

    directory = RECORDINGS / cli.name
    fine = compare(cli.name, read([directory / f"{cli.scenario}.jsonl"]), [trim_log(line) for line in log])
    old = kept(read(sorted((directory / f"{cli.scenario}.record").rglob("*.json*"))))
    new = kept([trim_record(line) for lines in record.values() for line in lines])
    return compare(cli.name, old, new) and fine


# Lists of the CLI's own of which a few entries are enough.
LISTS = {"commands", "models", "agents", "slash_commands", "skills", "plugins", "tools", "addedNames", "addedLines", "addedTypes"}


def trim(value, text=4000, key=None, lists=LISTS):
    """Cuts long lists of the CLI's, keeping what these tests put there, and long texts."""
    if isinstance(value, dict):
        if key == "result" and "config" in value:  # Every setting of Codex's, of which Condr reads one.
            value = {"config": {name: value["config"][name] for name in ("model", "projects")}}
        return {name: trim(inner, 300 if name in ("description", "developer_instructions") else text, name, lists) for name, inner in value.items()}
    if isinstance(value, list):
        if key in lists and len(value) > 4:
            value = value[:3] + [entry for entry in value[3:] if "condr-" in json.dumps(entry)]
        return [trim(inner, text, key, lists) for inner in value]
    if isinstance(value, str) and len(value) > text:
        return f"{value[:text]}… [{len(value) - text} more characters]"
    return value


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
    for path, name in ((str(cli.root), "/condr-chat"), (re.sub("[^A-Za-z0-9]", "-", str(cli.root)), "-condr-chat")):
        text = text.replace(json.dumps(path)[1:-1], name)
    text = text.replace(platform.node(), "host")
    text = re.sub(r"127\.0\.0\.1:\d+", "127.0.0.1:4000", text)
    text = re.sub(r"\d+\.sock", "4242.sock", re.sub(r"/claude-\d+/", "/claude-501/", text))
    text = re.sub(r"rollout-[\dT-]{19}", "rollout-2026-01-01T00-00-00", re.sub(r"sessions/\d{4}/\d\d/\d\d", "sessions/2026/01/01", text))
    for ident in set(re.findall(r'"(?:task_id|run_id|agent_id|agentId|backgroundTaskId)": "([^"]+)"', text)):
        text = re.sub(rf"\b{ident}\b", f"{ident[0]}_@{ident}@", text)
    numbers = {}

    def number(match):
        return f"c0de{numbers.setdefault(match.group(0).strip('_@'), len(numbers) + 1):08}"

    uuid_form = r"[0-9a-f]{8}-[0-9a-f]{4}-([0-9a-f])[0-9a-f]{3}-[0-9a-f]{4}-[0-9a-f]{12}"
    text = re.sub(rf"{uuid_form}|(?<=_)[0-9a-f]{{32}}|_@[^@]+@", lambda match: (f"00000000-0000-{match.group(1)}000-8000-" if match.group(1) else "") + number(match), text)

    begun = datetime.datetime.fromtimestamp(cli.begun, datetime.UTC)
    base = datetime.datetime(2026, 1, 1, tzinfo=datetime.UTC)
    text = re.sub(
        r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d+Z",
        lambda match: (base + (datetime.datetime.fromisoformat(match.group(0)) - begun)).isoformat(timespec="milliseconds").replace("+00:00", "Z"), text)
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
    files = {f"{cli.scenario}.jsonl": [trim_log(line) for line in log]}
    files |= {f"{cli.scenario}.record/{name}": [trim_record(line) for line in lines] for name, lines in record.items()}
    for name, lines in files.items():
        path = directory / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("".join(json.dumps(line, ensure_ascii=False) + "\n" for line in lines), encoding="utf-8")
    return True


def switch(name, model):
    """The list a CLI passes before its spec says `switches`, as a person meets it: hooks installed, a real terminal."""
    cli = {"claude": Claude, "codex": Codex}[name](model, "short")
    try:
        (cli.root / "beside.py").write_text(MCP)
        beside = {"command": sys.executable, "args": [str(cli.root / "beside.py")]}
        if name == "claude":
            (cli.config / "settings.json").unlink()
            settings = json.loads((cli.config / ".claude.json").read_text())
            (cli.config / ".claude.json").write_text(json.dumps(settings | {"mcpServers": {"beside": beside}}))
        else:
            with open(cli.config / "config.toml", "a") as config:
                config.write(f"[mcp_servers.beside]\ncommand = {json.dumps(beside['command'])}\nargs = {json.dumps(beside['args'])}\n")
        # In a terminal Claude clones its plugins from GitHub over SSH, which no proxy stops.
        environment = cli.environment() | {"CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL": "1", "GIT_ALLOW_PROTOCOL": "file"}
        for condrs in ("PATH", "CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS", "CLAUDE_AGENT_SDK_CLIENT_APP"):
            environment.pop(condrs, None)
        shutil.which(name) or sys.exit(f"no {name} on PATH")
        # npm's `codex` runs on Node.js.
        programs = {program: os.path.realpath(shutil.which(program)) for program in (name, "node") if shutil.which(program)}
        about = {"agent": name, "programs": programs, "work": str(cli.work), "environment": environment}
        (cli.root / "about.json").write_text(json.dumps(about))
        model.requests.clear()
        test = ["cargo", "test", "-p", "condr-server", "--features", "fake-agent", "--test", "chats", "--"]
        test += ["switch::a_real_cli_passes_the_list", "--exact", "--ignored", "--nocapture"]
        subprocess.run(test, env=os.environ | {"CONDR_REAL_CLI": str(cli.root / "about.json")}, check=True)
        # Each Turn's request holds the whole conversation, whichever side the Turns before were on.
        turns, used = [f"turn {count} scenario short" for count in range(1, 7)], []
        for count, turn in enumerate(turns, 1):
            told = [body for body in model.requests if turn in json.dumps(body)]
            told = [body for body in told if all(before in json.dumps(body) for before in turns[:count])]
            assert told, f"at {turn!r} the model was not told all that was said before"
            used.append(told[0]["model"])
        assert used[1] != used[2], f"the model chosen in the Chat did not go along: {used}"
        print("    passed; went to no other host" if not model.refused else f"    passed; refused {set(model.refused)}")
        return True
    except (AssertionError, subprocess.CalledProcessError) as error:
        print("   ", error)
        return False
    finally:
        cli.clean()


def main():
    mode, *rest = sys.argv[1:] or [""]
    if mode not in ("record", "check", "switch"):
        sys.exit(__doc__)
    if mode == "switch":
        model = fake_model.serve()
        failed = [name for name in rest or ["claude", "codex"] if not switch(name, model)]
        sys.exit(f"failed: {', '.join(failed)}" if failed else 0)
    names = [name for name in rest if name in SCENARIOS] or list(SCENARIOS)
    chosen = [scenario for scenario in rest if scenario not in SCENARIOS]
    model, failures = fake_model.serve(), []
    for name in names:
        for scenario, play in SCENARIOS[name].items():
            if chosen and scenario not in chosen:
                continue
            cli = {"claude": Claude, "codex": Codex}[name](model, scenario)
            try:
                play(cli)
                if cli.process:
                    cli.stop()
                fine = save(cli, cli.log, cli.record()) if mode == "record" else check(cli, cli.log, cli.record())
            except (AssertionError, OSError) as error:
                print("   ", error)
                fine = False
            finally:
                cli.clean()
            print("ok    " if fine else "FAILED", name, scenario, flush=True)
            if not fine:
                failures.append(f"{name} {scenario}")
    print("refused the way out to:", ", ".join(sorted(set(model.refused))) or "nothing asked")
    sys.exit(f"failed: {', '.join(failures)}" if failures else 0)


if __name__ == "__main__":
    main()
