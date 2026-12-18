// The simulated Session the home page runs: its Devices, its agents, what each one prints and
// when its state changes. Pure data and a stepper, no DOM, so the build renders the first frame
// from it and the browser keeps it running. The scene follows the offscreen screenshots
// (crates/condr-gui/src/app/screenshots/website.rs): a Ports page change on forward-port-form,
// with build-box and gpu-box as remote Devices.

export type AgentState = "working" | "blocked" | "done" | "error" | "idle";
export type Kind = "claude" | "codex" | "opencode" | "shell";
export type Tone = "dim" | "bold" | "prompt" | "add" | "del" | "hunk" | "ok" | "warn" | "err" | "accent";
export type Line = [text: string, tone?: Tone];

interface Step {
  /** Seconds after the step before. */
  after: number;
  out?: Line[];
  /** The agent stops Blocked on this until someone answers it. */
  block?: string;
  /** The agent stops on this error and retries after a while. */
  fail?: string;
}

interface Task {
  title: string;
  steps: Step[];
}

export interface AgentDef {
  id: string;
  kind: Kind;
  workspace: string;
  device: string;
  tasks: Task[];
}

export interface Agent {
  def: AgentDef;
  task: number;
  step: number;
  /** Seconds left before the next step runs. */
  wait: number;
  state: AgentState;
  detail: string;
  /** Session time the state began, as shown. */
  since: number;
  /** Seconds spent in the current stopped state, for answering and retrying. */
  timer: number;
  lines: Line[];
  /** What a visitor typed into the agent's Pane, run in place of its script's task. */
  custom?: Task;
}

export interface Session {
  t: number;
  agents: Agent[];
}

export const KIND_NAME: Record<Kind, string> = { claude: "Claude Code", codex: "Codex", opencode: "OpenCode", shell: "Terminal" };

export const DEVICES = [
  { name: "MacBook", local: true, via: "this machine" },
  { name: "build-box", via: "SSH" },
  { name: "gpu-box", via: "P2P" },
  { name: "macmini", via: "Direct" },
] as const;

export const WORKSPACES: Record<string, { device: string; branch: string; color: string }> = {
  condr: { device: "MacBook", branch: "forward-port-form", color: "#b05c80" },
  dotfiles: { device: "MacBook", branch: "main", color: "#6a70b8" },
  "admin-dashboard": { device: "build-box", branch: "main", color: "#a4673a" },
  "ml-pipeline": { device: "gpu-box", branch: "sweep", color: "#388068" },
  blog: { device: "macmini", branch: "main", color: "#3d7ea6" },
};

const claudeEdit = (file: string, adds: number, dels: number, diff: Line[]): Line[] => [
  [`● Update(${file})`, "bold"],
  [`  ⎿  Updated ${file.split("/").pop()} with ${adds} additions and ${dels} removals`, "dim"],
  ...diff,
];

const DEFS: AgentDef[] = [
  {
    id: "claude",
    kind: "claude",
    workspace: "condr",
    device: "MacBook",
    tasks: [
      {
        title: "Add a form to forward a port",
        steps: [
          { after: 0, out: [["> Add a form to the Ports page to forward a port", "prompt"]] },
          { after: 1.6, out: [["● I'll read how the Ports page lists forwards."]] },
          { after: 1.4, out: [["● Read(crates/condr-gui/src/app/ports.rs)", "bold"], ["  ⎿  Read 412 lines", "dim"]] },
          { after: 2.2, out: [["● Search(pattern: \"PortsScope\")", "bold"], ["  ⎿  Found 6 files", "dim"]] },
          {
            after: 2.6,
            out: claudeEdit("crates/condr-gui/src/app/ports.rs", 38, 4, [
              ["     131 +    fn forward_form(&mut self) -> Form {", "add"],
              ["     132 +        let port = InputState::new(cx);", "add"],
              ["     133 +        let local = InputState::new(cx);", "add"],
              ["     138 -        // A form to add a forward comes later.", "del"],
            ]),
          },
          { after: 3, out: [["● Bash(cargo test -p condr-gui ports)", "bold"], ["  ⎿  test result: ok. 14 passed; 0 failed", "dim"]] },
          { after: 2.4, out: [["● The Ports page has a Forward a Port form now."], ["  It checks the port and picks a free local one."]] },
        ],
      },
      {
        title: "Remember the last forwarded ports",
        steps: [
          { after: 0, out: [["> Remember the forwards across restarts, per Device", "prompt"]] },
          { after: 1.5, out: [["● Read(crates/condr-gui/src/app/gui_state.rs)", "bold"], ["  ⎿  Read 268 lines", "dim"]] },
          {
            after: 2.8,
            out: claudeEdit("crates/condr-gui/src/app/gui_state.rs", 21, 2, [
              ["      88 +    pub forwards: Vec<Forward>,", "add"],
              ["      94 -    pub ports_open: bool,", "del"],
              ["      94 +    pub ports: PortsState,", "add"],
            ]),
          },
          { after: 3.2, out: [["● Bash(cargo test -p condr-gui gui_state)", "bold"], ["  ⎿  test result: ok. 9 passed; 0 failed", "dim"]] },
          { after: 2, out: [["● Forwards now come back after a restart."]] },
        ],
      },
    ],
  },
  {
    id: "codex",
    kind: "codex",
    workspace: "condr",
    device: "MacBook",
    tasks: [
      {
        title: "Write tests for the ports form",
        steps: [
          { after: 0, out: [["› Write tests for the new forward form", "prompt"]] },
          { after: 2, out: [["• Explored", "bold"], ["  └ Read ports.rs, tests/visual/ports.rs", "dim"]] },
          { after: 3, out: [["• Ran cargo test -p condr-gui ports_form", "bold"], ["  └ running 0 tests", "dim"]] },
          { after: 3.4, out: [["• Edited src/app/tests/ports.rs (+64 -0)", "bold"], ["    41 +#[gpui::test]", "add"], ["    42 +fn rejects_a_taken_port() {", "add"]] },
          { after: 3.6, out: [["• Ran cargo test -p condr-gui ports_form", "bold"], ["  └ test result: ok. 6 passed; 0 failed", "ok"]] },
          { after: 1.8, out: [["Added six tests: a taken port, a port out of range,"], ["and the four ways a forward can close."]] },
        ],
      },
      {
        title: "Review the ports form diff",
        steps: [
          { after: 0, out: [["› Review the diff on forward-port-form", "prompt"]] },
          { after: 2.4, out: [["• Ran git diff main...forward-port-form --stat", "bold"], ["  └ 6 files changed, +211 -19", "dim"]] },
          { after: 3.6, out: [["• Explored", "bold"], ["  └ Read ports.rs, gui_state.rs", "dim"]] },
          { after: 3, out: [["Two findings:", "bold"], ["1. ports.rs:142 keeps the form open on failure."], ["2. The local port field accepts 0."]] },
        ],
      },
    ],
  },
  {
    id: "shell",
    kind: "shell",
    workspace: "condr",
    device: "MacBook",
    tasks: [
      {
        title: "cargo test",
        steps: [
          { after: 0, out: [["~/condr forward-port-form ❯ cargo test ports", "accent"]] },
          { after: 1.2, out: [["   Compiling condr-gui (crates/condr-gui)", "ok"]] },
          { after: 4.2, out: [["    Finished `test` profile in 8.41s", "ok"], ["     Running unittests src/main.rs", "dim"]] },
          { after: 0.6, out: [["test ports::lists_forwards ... ok"]] },
          { after: 0.3, out: [["test ports::form_checks_the_port ... ok"]] },
          { after: 0.4, out: [["test ports::forwards_a_port ... ok"]] },
          { after: 0.5, out: [["test ports::closes_a_forward ... ok"]] },
          { after: 0.6, out: [[""], ["test result: ok. 4 passed; 0 failed", "ok"]] },
        ],
      },
    ],
  },
  {
    id: "stats",
    kind: "claude",
    workspace: "admin-dashboard",
    device: "build-box",
    tasks: [
      {
        title: "Implement statistics page",
        steps: [
          { after: 0, out: [["> Implement the statistics page with weekly totals", "prompt"]] },
          { after: 2.4, out: [["● Read(src/pages/stats.tsx)", "bold"], ["  ⎿  Read 96 lines", "dim"]] },
          {
            after: 3.4,
            out: claudeEdit("src/pages/stats.tsx", 52, 6, [
              ["      12 +  const weeks = useWeeklyTotals(range);", "add"],
              ["      13 +  return <TotalsChart weeks={weeks} />;", "add"],
            ]),
          },
          { after: 2.6, out: [["● Bash(pnpm test --filter dashboard)", "bold"]], block: "Bash: pnpm test --filter dashboard" },
          { after: 2.8, out: [["  ⎿  Tests  24 passed (24)", "dim"]] },
          { after: 2, out: [["● The statistics page shows weekly totals with a range picker."]] },
        ],
      },
      {
        title: "Cache the weekly totals",
        steps: [
          { after: 0, out: [["> Cache the weekly totals for an hour", "prompt"]] },
          { after: 2.6, out: [["● Read(src/api/totals.ts)", "bold"], ["  ⎿  Read 58 lines", "dim"]] },
          { after: 3.4, out: claudeEdit("src/api/totals.ts", 14, 3, [["      21 +  return cache.wrap(key, HOUR, () => query(range));", "add"]]) },
          { after: 3, out: [["● Totals are cached for an hour per range."]] },
        ],
      },
    ],
  },
  {
    id: "csv",
    kind: "codex",
    workspace: "admin-dashboard",
    device: "build-box",
    tasks: [
      {
        title: "Add CSV export",
        steps: [
          { after: 0, out: [["› Add a CSV export to the orders table", "prompt"]] },
          { after: 3, out: [["• Explored", "bold"], ["  └ Read OrdersTable.tsx, export.ts", "dim"]] },
          { after: 4.4, out: [["• Edited src/lib/export.ts (+41 -0)", "bold"]] },
          { after: 4, out: [["• Ran pnpm vitest export", "bold"], ["  └ 5 passed", "ok"]] },
          { after: 2.4, out: [["The orders table has Export CSV; it streams rows, so large ranges work."]] },
        ],
      },
    ],
  },
  {
    id: "loader",
    kind: "claude",
    workspace: "ml-pipeline",
    device: "gpu-box",
    tasks: [
      {
        title: "Profile the data loader",
        steps: [
          { after: 0, out: [["> Profile the data loader and find the slow step", "prompt"]] },
          { after: 3, out: [["● Bash(python -m cProfile -s cumtime train.py --steps 50)", "bold"], ["  ⎿  decode_jpeg  41.2s cumulative", "dim"]] },
          { after: 3.4, fail: "API Error: 529 Overloaded" },
          { after: 2.6, out: [["● Decoding on the CPU is the bottleneck; moving it to the GPU"], ["  cuts an epoch from 14 to 6 minutes."]] },
        ],
      },
    ],
  },
  {
    id: "sweep",
    kind: "opencode",
    workspace: "ml-pipeline",
    device: "gpu-box",
    tasks: [
      {
        title: "Sweep batch sizes",
        steps: [
          { after: 0, out: [["> Sweep batch sizes 32 to 512 and plot throughput", "prompt"]] },
          { after: 4, out: [["◇ Running sweep.py --sizes 32,64,128,256,512", "bold"]] },
          { after: 6, out: [["  256 is fastest: 1,840 samples/s", "ok"]] },
          { after: 3, out: [["Plot written to plots/batch-sweep.png"]] },
        ],
      },
    ],
  },
  {
    id: "notes",
    kind: "opencode",
    workspace: "blog",
    device: "macmini",
    tasks: [
      {
        title: "Draft the release notes",
        steps: [
          { after: 0, out: [["> Draft the release notes from the merged pull requests", "prompt"]] },
          { after: 5, out: [["◇ Read 23 pull requests", "bold"]] },
          { after: 6, out: [["Draft saved to posts/release-notes.md"]] },
        ],
      },
    ],
  },
];

// How each agent stands when the page first loads: a task and step into its script, so the
// first frame is mid-flight. Two agents need you from the start, as in the screenshots.
const START: Record<string, [task: number, step: number]> = {
  claude: [0, 4],
  codex: [0, 3],
  shell: [0, 4],
  stats: [0, 4],
  csv: [0, 2],
  loader: [0, 3],
  sweep: [0, 2],
  notes: [0, 3],
};

const KEEP = 80;
/** Live, a Blocked agent is answered after this long, as if from the phone. */
const ANSWER_AFTER = 75;
const RETRY_AFTER = 50;
/** Live, a Done agent gets its next task after this long, each a little apart from the rest. */
const NEXT_AFTER = 6;

const push = (a: Agent, out: Line[] = []) => {
  a.lines.push(...out);
  if (a.lines.length > KEEP) a.lines.splice(0, a.lines.length - KEEP);
};

const set = (s: Session, a: Agent, state: AgentState, detail = "") => {
  a.state = state;
  a.detail = detail;
  a.since = s.t;
  a.timer = 0;
};

/** The task an agent is on: its script's, or the one a visitor typed. */
export const taskOf = (a: Agent) => a.custom ?? a.def.tasks[a.task];

/** Runs one step; false when the agent stopped on it. */
const run = (s: Session, a: Agent): boolean => {
  const steps = taskOf(a).steps;
  const step = steps[a.step];
  // Agent CLIs leave a blank line before each block; a line that starts with a space goes on the one above.
  if (a.def.kind !== "shell" && a.lines.length && step.out?.length && !step.out[0][0].startsWith(" ")) push(a, [[""]]);
  push(a, step.out);
  a.step++;
  a.wait = a.step < steps.length ? steps[a.step].after : 0;
  if (step.block) return set(s, a, "blocked", step.block), false;
  if (step.fail) return set(s, a, "error", step.fail), push(a, [[`  ⎿  ${step.fail}`, "err"]]), false;
  if (a.step >= steps.length) {
    // A shell has no task to finish; it waits at its prompt and runs again.
    set(s, a, a.def.kind === "shell" ? "idle" : "done");
    return false;
  }
  return true;
};

const begin = (s: Session, a: Agent, task: number) => {
  a.task = task % a.def.tasks.length;
  a.custom = undefined;
  a.step = 0;
  a.wait = 0;
  // Once its script has played through, an agent starts over on a clear screen, as after /clear.
  if (a.def.kind === "shell" || task >= a.def.tasks.length) a.lines = [];
  set(s, a, "working");
};

export const create = (): Session => {
  const s: Session = { t: 0, agents: [] };
  for (const def of DEFS) {
    const a: Agent = { def, task: 0, step: 0, wait: 0, state: "working", detail: "", since: 0, timer: 0, lines: [] };
    const [task, step] = START[def.id];
    begin(s, a, task);
    while (a.step < step && run(s, a));
    // Started a while ago, so the first frame shows times like a Session that has been running.
    a.since = -60 * (3 + def.id.length);
    s.agents.push(a);
  }
  s.t = 0;
  return s;
};

/**
 * A visitor typed `text` into the agent's Pane. The agent takes it up at once, and says
 * plainly that nothing really runs here.
 */
export const send = (s: Session, a: Agent, text: string) => {
  const honest = `This Session is simulated, so nothing ran. In Condr, ${a.def.kind === "shell" ? "your own shell" : KIND_NAME[a.def.kind]} runs here.`;
  const steps: Step[] =
    a.def.kind === "shell"
      ? [{ after: 0, out: [[`~/condr forward-port-form ❯ ${text}`, "accent"]] }, { after: 0.4, out: [[honest, "dim"]] }]
      : a.def.kind === "claude"
        ? [
            { after: 0, out: [[`> ${text}`, "prompt"]] },
            { after: 1.4, out: [["● Read(crates/condr-gui/src/app/ports.rs)", "bold"], ["  ⎿  Read 412 lines", "dim"]] },
            { after: 2, out: [[`● ${honest}`]] },
          ]
        : [
            { after: 0, out: [[`${a.def.kind === "codex" ? "›" : ">"} ${text}`, "prompt"]] },
            { after: 1.8, out: [[a.def.kind === "codex" ? "• Explored" : "◇ Read ports.rs", "bold"], ["  └ Read ports.rs", "dim"]] },
            { after: 2, out: [[honest]] },
          ];
  a.custom = { title: text, steps };
  a.step = 0;
  a.wait = 0;
  set(s, a, "working");
};

/** Answers a Blocked agent (Allow) or retries an Error. */
export const answer = (s: Session, a: Agent) => {
  if (a.state === "blocked" || a.state === "error") {
    if (a.state === "error") push(a, [["  Retrying…", "dim"]]);
    set(s, a, "working");
  }
};

/**
 * Moves the Session `dt` seconds on. Live, somebody is at the window: Blocked agents get
 * answered, errors retried and finished agents handed their next task. Not live (the window
 * closed, the visitor away), agents only run until they finish or stop on something.
 */
export const tick = (s: Session, dt: number, live = true) => {
  s.t += dt;
  for (const [i, a] of s.agents.entries()) {
    let left = dt;
    for (let guard = 0; guard < 200 && left > 0; guard++) {
      if (a.state === "working") {
        if (a.wait > left) {
          a.wait -= left;
          break;
        }
        left -= a.wait;
        run(s, a);
        continue;
      }
      // Only time somebody is around counts towards answering, retrying or the next task.
      if (!live) break;
      a.timer += left;
      left = 0;
      if (a.state === "blocked" && a.timer >= ANSWER_AFTER) answer(s, a);
      else if (a.state === "error" && a.timer >= RETRY_AFTER) answer(s, a);
      // A shell runs its tests again soon, but leaves what a visitor typed up a while.
      else if (a.state === "idle" && a.timer >= (a.custom ? 20 : 3)) begin(s, a, 0);
      else if (a.state === "done" && a.timer >= NEXT_AFTER + 2.5 * i) begin(s, a, a.task + 1);
    }
  }
};

export const byId = (s: Session, id: string) => s.agents.find((a) => a.def.id === id)!;

export const counts = (s: Session) => {
  const c = { working: 0, needs: 0, done: 0 };
  for (const a of s.agents) {
    if (a.def.kind === "shell") continue;
    if (a.state === "working") c.working++;
    else if (a.state === "blocked" || a.state === "error") c.needs++;
    else if (a.state === "done") c.done++;
  }
  return c;
};

export const elapsed = (seconds: number) => {
  const m = Math.floor(Math.max(seconds, 0) / 60);
  if (m < 1) return `${Math.floor(Math.max(seconds, 0))}s`;
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  return h < 24 ? `${h}h` : `${Math.floor(h / 24)}d`;
};

// Saving and restoring, so a visitor who comes back finds the agents further along.
interface Saved {
  at: number;
  t: number;
  agents: Pick<Agent, "task" | "step" | "wait" | "state" | "detail" | "since" | "timer" | "lines" | "custom">[];
}

export const save = (s: Session): Saved => ({
  at: Date.now(),
  t: s.t,
  agents: s.agents.map(({ task, step, wait, state, detail, since, timer, lines, custom }) => ({ task, step, wait, state, detail, since, timer, lines: lines.slice(-24), custom })),
});

export const restore = (saved: Saved): Session | undefined => {
  const s = create();
  if (saved?.agents?.length !== s.agents.length) return;
  s.t = saved.t;
  s.agents.forEach((a, i) => Object.assign(a, saved.agents[i]));
  return s;
};
