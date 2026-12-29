// Run with: node crates/condr-core/tests/opencode_plugin.mjs
import assert from "node:assert/strict"
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { setTimeout as delay } from "node:timers/promises"

const source = readFileSync(new URL("../src/agent/opencode.js", import.meta.url), "utf8")
const root = mkdtempSync(join(tmpdir(), "condr-opencode-test-"))
const originalCwd = process.cwd()
let dispose = () => {}
try {
  process.chdir(root)
  process.env.CONDR_ENV = "1"
  writeFileSync("agent-hook", `
    const fs = require("node:fs");
    let input = "";
    process.stdin.on("data", chunk => input += chunk);
    process.stdin.on("end", () => fs.appendFileSync("reports", JSON.stringify({
      event: process.argv[3], ...JSON.parse(input),
    }) + "\\n"));
  `)
  writeFileSync("reports", "")
  const plugin = (await import("data:text/javascript;base64," + Buffer.from(
    source.replace("__CONDR_EXECUTABLE__", JSON.stringify(process.execPath))
      .replace("__CONDR_AGENT__", '"opencode"').replace("__CONDR_AGENT_MARKER__", "opencode"),
  ).toString("base64"))).default
  const sessions = new Map([
    ["ses_A", { id: "ses_A" }], ["ses_B", { id: "ses_B" }],
    ["ses_child", { id: "ses_child", parentID: "ses_B" }],
  ])
  const status = new Map([["ses_A", "busy"], ["ses_B", "idle"]])
  const route = { current: { name: "home" } }
  let permission = [], question = []
  const reports = () => readFileSync("reports", "utf8").trim().split("\n").filter(Boolean).map(JSON.parse)
  const waitFor = async (predicate) => {
    const deadline = Date.now() + 5000
    while (!predicate()) {
      assert.ok(Date.now() < deadline, JSON.stringify(reports()))
      await delay(20)
    }
  }
  const state = { ready: false, session: {
    get: id => sessions.get(id), status: id => ({ type: status.get(id) }),
    permission: () => permission, question: () => question,
  } }
  const dialog = { open: true }
  await plugin.tui({
    route, state, ui: { dialog },
    client: { session: { get: async ({ sessionID }) => ({ data: sessions.get(sessionID) }) } },
    lifecycle: { onDispose: fn => { dispose = fn } },
  })
  state.ready = true
  await delay(250)
  assert.equal(reports().length, 0, "a first-run dialog is not a prompt")
  dialog.open = false
  // The home screen takes a prompt before any conversation exists.
  await waitFor(() => reports().length > 0)
  assert.deepEqual(reports()[0], { event: "session-start" }, "the home screen is Idle with no session")
  route.current = { name: "session", params: { sessionID: "ses_A" } }
  await waitFor(() => reports().at(-1)?.event === "prompt-submit")
  route.current = { name: "session", params: { sessionID: "ses_B" } }
  await waitFor(() => reports().at(-1)?.session_id === "ses_B" && reports().at(-1)?.event === "stop")
  const switchedAt = reports().findIndex(report => report.session_id === "ses_B")
  // An old root finishing cannot replace the selected conversation.
  status.set("ses_A", "idle")
  permission = [{ id: "permission", title: "Run cargo test" }]
  await waitFor(() => reports().at(-1)?.event === "permission-request")
  assert.equal(reports().at(-1).detail, "Run cargo test", "a permission says what it is for")
  permission = []
  question = [{ id: "question", questions: [{ question: "Which DB?" }] }]
  await waitFor(() => reports().at(-1)?.event === "question-asked")
  assert.equal(reports().at(-1).detail, "Which DB?", "a question carries its text")
  question = []
  route.current = { name: "session", params: { sessionID: "ses_child" } }
  await delay(250)
  assert.ok(reports().slice(switchedAt).every(report => report.session_id === "ses_B"))
  // MiMo Code's state has no session lookup.
  delete state.session.get
  route.current = { name: "session", params: { sessionID: "ses_A" } }
  await waitFor(() => reports().at(-1)?.session_id === "ses_A" && reports().at(-1)?.event === "stop")
  route.current = { name: "session", params: { sessionID: "ses_child" } }
  await delay(250)
  assert.equal(reports().at(-1).session_id, "ses_A")
  dispose()
  const before = reports().length
  route.current = { name: "session", params: { sessionID: "ses_B" } }
  await delay(150)
  assert.equal(reports().length, before)
  console.log("OpenCode: first-run dialog, home screen, existing-session switch, stale root, child isolation, status and disposal passed")
} finally {
  dispose()
  process.chdir(originalCwd)
  rmSync(root, { recursive: true, force: true })
}
