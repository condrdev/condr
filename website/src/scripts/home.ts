// The home page's behaviour: the simulated Session running in the window, the status line,
// and each chapter's demo. Everything here enhances markup that already shows a complete first
// frame; with reduced motion the demos only answer clicks.
import { DEVICES, KIND_NAME, answer, byId, counts, create, restore, save, send, tick, type Session } from "./session";
import { deviceAgents, dot, mark, paneTitle, screen, sidebar, workspaceAgents, workspacePanes } from "./render";
import { TODOS, columns, termFoot, termHead } from "./tasks";
import { details, rows, visible } from "./graph";
import { FILES, changes, diff, diffHead } from "./diff";

const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
const $ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document) => root.querySelector<T>(sel)!;
const $$ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document) => [...root.querySelectorAll<T>(sel)];
const hhmm = (d: Date) => d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });
const human = (seconds: number) => {
  const m = Math.round(seconds / 60);
  if (m < 60) return `${m} minute${m === 1 ? "" : "s"}`;
  const h = Math.round(m / 60);
  if (h < 48) return `${h} hour${h === 1 ? "" : "s"}`;
  return `${Math.round(h / 24)} days`;
};
const seen = (el: Element, cb: (on: boolean) => void, threshold = 0) =>
  new IntersectionObserver(([e]) => cb(e.isIntersecting), { threshold }).observe(el);

// Moves elements keyed by data-key from where they were to where `update` puts them, and fades
// in the new ones, so a row that changes state slides to its new place.
const flip = (root: HTMLElement, update: () => void) => {
  const before = new Map($$("[data-key]", root).map((el) => [el.dataset.key, el.getBoundingClientRect()]));
  update();
  if (still) return;
  for (const el of $$("[data-key]", root)) {
    const was = before.get(el.dataset.key);
    const now = el.getBoundingClientRect();
    if (!was) el.animate([{ opacity: 0, transform: "translateY(6px)" }, { opacity: 1, transform: "none" }], { duration: 360, easing: "cubic-bezier(.16,1,.3,1)" });
    else if (Math.abs(was.top - now.top) + Math.abs(was.left - now.left) > 1)
      el.animate([{ transform: `translate(${was.left - now.left}px, ${was.top - now.top}px)` }, { transform: "none" }], { duration: 560, easing: "cubic-bezier(.16,1,.3,1)" });
  }
};

/* ---- Status line messages ---- */

const statusMessage = $("[data-status-message]");
let messageTimer = 0;
const say = (text: string, ms = 5200) => {
  statusMessage.textContent = text;
  statusMessage.parentElement!.classList.add("has-message");
  clearTimeout(messageTimer);
  messageTimer = window.setTimeout(() => statusMessage.parentElement!.classList.remove("has-message"), ms);
};

/* ---- The Session: picked up from the last visit, as the app would ---- */

// Versioned, so a Session saved before the agents' lines changed is not restored.
const KEY = "condr.home.session.2";
let session: Session = create();
try {
  const raw = localStorage.getItem(KEY);
  const saved = raw && JSON.parse(raw);
  const back = saved && restore(saved);
  if (back) {
    const away = Math.min((Date.now() - saved.at) / 1000, 30 * 86400);
    if (away > 90) {
      tick(back, away, false);
      const c = counts(back);
      setTimeout(() => say(`Welcome back. You left ${human(away)} ago and the agents kept going: ${c.done} done, ${c.needs} ${c.needs === 1 ? "needs" : "need"} you.`, 9000), 1400);
    }
    session = back;
  }
} catch {
  // No storage (a private window, blocked site data): every visit starts fresh.
}
const persist = () => {
  try {
    localStorage.setItem(KEY, JSON.stringify(save(session)));
  } catch {}
};
addEventListener("pagehide", persist);
let hiddenAt = 0;
document.addEventListener("visibilitychange", () => {
  if (document.hidden) {
    hiddenAt = Date.now();
    persist();
  } else if (hiddenAt && Date.now() - hiddenAt > 60_000) {
    // The tab was put away, not the agents: they ran on, as they would on a Server.
    const away = (Date.now() - hiddenAt) / 1000;
    tick(session, away, false);
    say(`Back after ${human(away)}. The agents kept working while this tab was hidden.`);
  }
});

/* ---- Live Panes: an agent's screen, redrawn as it prints ---- */

// The showcase view on screen, set by the showcase (below); only it draws.
let view = "agents";

type LivePane = { id: string; screen: HTMLElement; title: HTMLElement; sig: string };
const livePane = (el: HTMLElement): LivePane => ({ id: el.dataset.pane!, screen: $("[data-screen]", el), title: $("[data-title]", el), sig: "" });
const paneSig = (id: string) => {
  const a = byId(session, id);
  return `${a.lines.length}${a.state}${a.task}${a.custom?.title}${a.state === "working" ? Math.floor(session.t * 8) : ""}`;
};
const drawLive = (list: LivePane[]) => {
  for (const p of list) {
    const key = paneSig(p.id);
    if (key === p.sig) continue;
    p.sig = key;
    const a = byId(session, p.id);
    p.screen.innerHTML = screen(a, session.t);
    p.screen.scrollTop = p.screen.scrollHeight;
    p.title.innerHTML = paneTitle(a);
  }
};

const sig = (s: Session) => s.agents.map((a) => `${a.state}${a.task}${a.detail}${a.custom?.title ?? ""}`).join() + Math.floor(s.t / 30);

/* ---- Agents: the sidebar opens a Workspace or an agent, and its Tab shows that Workspace ---- */

const app = $("[data-app]");
const appSidebar = $("[data-sidebar]", app);
const appPanes = $("[data-panes]", app);
const appTab = $("[data-app-tab]", app);
let openWs = "condr";
let focusAgent = "claude";
let appPaneList = $$("[data-pane]", appPanes).map(livePane);
let sidebarSig = "";
let tabHtml = "";

const renderWindow = () => {
  drawLive(appPaneList);
  const first = workspaceAgents(session, openWs)[0];
  const tab = first ? `${dot(first.state)}1&nbsp; ${first.def.kind === "shell" ? "Terminal" : KIND_NAME[first.def.kind]}` : "1&nbsp; Terminal";
  if (tab !== tabHtml) appTab.innerHTML = tabHtml = tab;
  const k = sig(session) + openWs + focusAgent;
  if (k !== sidebarSig) {
    sidebarSig = k;
    flip(appSidebar, () => (appSidebar.innerHTML = sidebar(session, { focus: openWs, agent: focusAgent })));
  }
};

const openWorkspace = (ws: string, agent?: string) => {
  const mine = workspaceAgents(session, ws);
  openWs = ws;
  focusAgent = agent ?? mine[0]?.def.id ?? "";
  appPanes.dataset.n = String(mine.length);
  appPanes.innerHTML = workspacePanes(session, ws, focusAgent);
  appPaneList = $$("[data-pane]", appPanes).map(livePane);
  renderWindow();
};
appSidebar.addEventListener("click", (e) => {
  const b = (e.target as Element).closest<HTMLElement>("[data-ws], [data-agent]");
  if (!b) return;
  if (b.dataset.ws) return openWorkspace(b.dataset.ws);
  const a = byId(session, b.dataset.agent!);
  openWorkspace(a.def.workspace, a.def.id);
});
// A click in a Pane focuses it and its input, as a terminal takes the keyboard.
appPanes.addEventListener("click", (e) => {
  const el = (e.target as Element).closest<HTMLElement>("[data-pane]");
  if (!el) return;
  focusAgent = el.dataset.pane!;
  for (const p of $$(".pane", appPanes)) p.classList.toggle("is-focused", p === el);
  if (!(e.target as Element).closest("button, input")) $<HTMLInputElement>("[data-type]", el)?.focus({ preventScroll: true });
  renderWindow();
});

// Anywhere on the page: "1. Yes" in a permission box or "Try again" answers its agent, and
// Enter in a Pane's input sends what was typed.
document.addEventListener("click", (e) => {
  const id = (e.target as Element).closest<HTMLElement>("[data-answer]")?.dataset.answer;
  if (!id) return;
  const a = byId(session, id);
  if (a.state !== "blocked" && a.state !== "error") return;
  answer(session, a);
  say(`${KIND_NAME[a.def.kind]} on ${a.def.device} is working again.`);
});
document.addEventListener("keydown", (e) => {
  const input = e.target instanceof HTMLInputElement && e.target.dataset.type ? e.target : null;
  if (!input || e.key !== "Enter" || e.isComposing || !input.value.trim()) return;
  send(session, byId(session, input.dataset.type!), input.value.trim().slice(0, 120));
  input.value = "";
});

/* ---- Tasks: the board from the same Session; a card opens its agent under it ---- */

const tasksEl = $("[data-tasks]");
const tkBoard = $("[data-tk-board]", tasksEl);
const tkCols = Object.fromEntries($$("[data-tk-col]", tasksEl).map((el) => [el.dataset.tkCol!, { el, html: el.innerHTML }]));
const tkCounts = Object.fromEntries($$("[data-tk-n]", tasksEl).map((el) => [el.dataset.tkN!, el]));
const tkDevice = $<HTMLSelectElement>("[data-tk-device]", tasksEl);
const tkHead = $("[data-tk-head]", tasksEl);
const tkTitle = $("[data-tk-title]", tasksEl);
const tkScreen = $("[data-tk-screen]", tasksEl);
const tkFoot = $("[data-tk-foot]", tasksEl);
const todos = [...TODOS];
let tkSelected = "stats";
let tkSig = "";
let tkTermSig = "";
let tkFootSig = "";

const renderTasks = () => {
  const k = sig(session) + tkDevice.value + tkSelected + todos.length;
  if (k !== tkSig) {
    tkSig = k;
    flip(tkBoard, () => {
      for (const c of columns(session, todos, tkDevice.value, tkSelected)) {
        tkCounts[c.id].textContent = String(c.n);
        const col = tkCols[c.id];
        if (col.html !== c.html) col.el.innerHTML = col.html = c.html;
      }
    });
  }
  const a = byId(session, tkSelected);
  const key = paneSig(a.def.id);
  if (key !== tkTermSig) {
    tkTermSig = key;
    tkHead.innerHTML = termHead(a);
    tkTitle.innerHTML = paneTitle(a);
    tkScreen.innerHTML = screen(a, session.t);
    tkScreen.scrollTop = tkScreen.scrollHeight;
  }
  // The input is drawn once per agent, so typing in it is never interrupted.
  const foot = `${a.def.id}${a.state === "error"}`;
  if (foot !== tkFootSig) tkFoot.innerHTML = termFoot(a), (tkFootSig = foot);
};
tkBoard.addEventListener("click", (e) => {
  const id = (e.target as Element).closest<HTMLElement>("[data-card]")?.dataset.card;
  if (!id) return;
  tkSelected = id;
  renderTasks();
});
tkDevice.addEventListener("change", renderTasks);
$("[data-tk-new]", tasksEl).addEventListener("submit", (e) => {
  e.preventDefault();
  const input = $<HTMLInputElement>("input", e.currentTarget as HTMLElement);
  const title = input.value.trim();
  if (!title) return;
  todos.unshift({ title, device: tkDevice.value === "all" ? DEVICES[0].name : tkDevice.value });
  if (todos.length > 6) todos.pop();
  input.value = "";
  renderTasks();
});

/* ---- Git Graph: filter by text, branch or author; pick a commit ---- */

const graphEl = $("[data-graph]");
const ggRows = $("[data-gg-rows]", graphEl);
const ggDetails = $("[data-gg-details]", graphEl);
const ggText = $<HTMLInputElement>("[data-gg-text]", graphEl);
const ggRef = $<HTMLSelectElement>("[data-gg-ref]", graphEl);
const ggAuthor = $<HTMLSelectElement>("[data-gg-author]", graphEl);
let ggSelected = "86aaf317";
const renderGraph = () => {
  const f = { ref: ggRef.value, author: ggAuthor.value, text: ggText.value };
  const shown = visible(f);
  if (shown.length && !shown.some((c) => c.hash === ggSelected)) ggSelected = shown[0].hash;
  ggRows.innerHTML = rows(f, ggSelected);
  ggDetails.innerHTML = shown.length ? details(ggSelected) : "";
  for (const b of $$("[data-ref]", graphEl)) b.classList.toggle("is-current", b.dataset.ref === ggRef.value);
};
ggText.addEventListener("input", renderGraph);
ggRef.addEventListener("change", renderGraph);
ggAuthor.addEventListener("change", renderGraph);
graphEl.addEventListener("click", (e) => {
  const t = e.target as Element;
  const ref = t.closest<HTMLElement>("[data-ref]")?.dataset.ref;
  const hash = t.closest<HTMLElement>("[data-hash]")?.dataset.hash;
  if (ref !== undefined) ggRef.value = ggRef.value === ref ? "" : ref;
  else if (hash) ggSelected = hash;
  else return;
  renderGraph();
});
$(".gg-scroll", graphEl).addEventListener("keydown", (e) => {
  const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
  if (!step) return;
  e.preventDefault();
  const shown = $$("[data-hash]", ggRows).map((r) => r.dataset.hash!);
  ggSelected = shown[Math.max(0, Math.min(shown.indexOf(ggSelected) + step, shown.length - 1))] ?? ggSelected;
  renderGraph();
  $(".is-selected", ggRows)?.scrollIntoView({ block: "nearest" });
});

/* ---- Diff: the agent beside its change; pick a file, the layout, open folds ---- */

const diffEl = $("[data-diff]");
const diffPane = [livePane($("[data-pane]", diffEl))];
const dfTable = $("[data-df-table]", diffEl);
let dfFile = 0;
let dfSplit = false;
const dfOpen = new Set<number>();
const renderDiff = () => {
  dfTable.innerHTML = diff(FILES[dfFile], dfSplit, dfOpen);
  dfTable.classList.toggle("is-split", dfSplit);
  $("[data-df-head]", diffEl).innerHTML = diffHead(FILES[dfFile]);
  $("[data-df-files]", diffEl).innerHTML = changes(dfFile);
  for (const b of $$("[data-df-mode]", diffEl)) b.setAttribute("aria-pressed", String((b.dataset.dfMode === "split") === dfSplit));
};
diffEl.addEventListener("click", (e) => {
  const b = (e.target as Element).closest<HTMLElement>("[data-file], [data-df-mode], [data-fold]");
  if (!b) return;
  if (b.dataset.file) {
    dfFile = +b.dataset.file;
    dfOpen.clear();
    dfTable.parentElement!.scrollTop = 0;
  } else if (b.dataset.dfMode) dfSplit = b.dataset.dfMode === "split";
  else dfOpen.add(+b.dataset.fold!);
  renderDiff();
});

/* ---- Status line ---- */

const countEls = Object.fromEntries($$("[data-count]").map((el) => [el.dataset.count!, el]));
const clock = $("[data-clock]");
const renderStatus = () => {
  const c = counts(session);
  for (const [k, el] of Object.entries(countEls)) el.textContent = String(c[k as keyof typeof c]);
  clock.textContent = hhmm(new Date());
};

/* ---- Devices, drawn from the live Session ---- */

const net = $("[data-net]");
const nodes = $$("[data-node]").map((el) => ({ el, device: el.dataset.node!, list: $("[data-node-agents]", el) }));
let netOnScreen = false;
seen(net, (on) => (netOnScreen = on));
let netSig = "";

const renderChapters = () => {
  const k = sig(session);
  if (netOnScreen && k !== netSig) {
    netSig = k;
    for (const n of nodes) n.list.innerHTML = deviceAgents(session, n.device);
  }
};

/* ---- The loop: the Session runs in real time while the page is visible ---- */

let last = performance.now();
setInterval(() => {
  const now = performance.now();
  const dt = Math.min((now - last) / 1000, 0.5);
  last = now;
  if (document.hidden) return;
  tick(session, dt, true);
  if (view === "agents") renderWindow();
  else if (view === "tasks") renderTasks();
  else if (view === "diff") drawLive(diffPane);
  renderChapters();
  renderStatus();
}, 125);
setInterval(persist, 10_000);
renderStatus();

/* ---- Headlines light up dot by dot ---- */

// Each character of a Doto headline is its own span, so its dots can grow from unlit to lit
// in reading order (index.css, "Lit"). The heading keeps its words for assistive technology.
for (const h of $$("[data-lit]")) {
  const text = h.textContent!.replace(/ /g, " ");
  h.setAttribute("aria-label", text);
  let i = 0;
  h.innerHTML = text
    .split(" ")
    .map((word) => `<span class="w" aria-hidden="true">${[...word].map((ch) => `<span style="--i:${i++}">${ch}</span>`).join("")}</span>`)
    .join(" ");
  if (still) continue;
  h.classList.add("unlit");
  seen(h, (on) => on && h.classList.remove("unlit"), 0.6);
}

/* ---- The status line follows the chapter in view; number keys jump between them ---- */

const windowLinks = $$("[data-window]");
const chapters = windowLinks.map((a) => document.getElementById(a.dataset.window!)!);
const follow = () => {
  let current = -1;
  chapters.forEach((el, i) => {
    if (el.getBoundingClientRect().top < innerHeight * 0.5) current = i;
  });
  windowLinks.forEach((a, i) => (i === current ? a.setAttribute("aria-current", "true") : a.removeAttribute("aria-current")));
};
addEventListener("scroll", follow, { passive: true });
follow();
addEventListener("keydown", (e) => {
  if (e.metaKey || e.ctrlKey || e.altKey || (e.target as Element).closest("input, textarea, select, [contenteditable]")) return;
  if (/^[0-9]$/.test(e.key)) chapters[+e.key]?.scrollIntoView({ behavior: still ? "auto" : "smooth" });
});

/* ---- Panes: split a Tab and start any agent in it ---- */

// Each agent CLI's executable, as condr-core/src/agent/<id>.rs names it.
const EXE: Record<string, string> = {
  claude: "claude", codex: "codex", opencode: "opencode", pi: "pi", omp: "omp", antigravity: "agy", grok: "grok", cursor: "cursor-agent",
  copilot: "copilot", kimi: "kimi", qwen: "qwen", goose: "goose", kilo: "kilo", codebuddy: "codebuddy", minimax: "mcode", vibe: "vibe",
};
type Leaf = { id: number; agent?: string; name?: string };
type Split = { dir: "right" | "down"; a: Node; b: Node };
type Node = Leaf | Split;
const splitter = $("[data-splitter]");
const tabPanes = $("[data-tab-panes]");
const MAX = 6;
let nextId = 1;
let root: Node = { id: nextId++ };
let focused = 1;
const leaves = (n: Node): Leaf[] => ("dir" in n ? [...leaves(n.a), ...leaves(n.b)] : [n]);
const rects = (n: Node, x = 0, y = 0, w = 100, h = 100, out: (Leaf & { x: number; y: number; w: number; h: number })[] = []) => {
  if (!("dir" in n)) out.push({ ...n, x, y, w, h });
  else if (n.dir === "right") rects(n.a, x, y, w / 2, h, out), rects(n.b, x + w / 2, y, w / 2, h, out);
  else rects(n.a, x, y, w, h / 2, out), rects(n.b, x, y + h / 2, w, h / 2, out);
  return out;
};
const replace = (n: Node, id: number, f: (leaf: Leaf) => Node | null): Node | null => {
  if (!("dir" in n)) return n.id === id ? f(n) : n;
  const a = replace(n.a, id, f);
  const b = replace(n.b, id, f);
  if (!a) return b;
  if (!b) return a;
  return { ...n, a, b };
};
const prompt = `<span class="t-accent">~/code/condr</span> <span class="t-dim">forward-port-form</span> <span class="t-accent">❯</span> `;
const bootScreen = (leaf: Leaf) =>
  leaf.agent
    ? `${prompt}${EXE[leaf.agent]}\n\n  <span class="t-bold">${leaf.name}</span>\n  <span class="t-dim">~/code/condr · forward-port-form</span>\n\n<span class="t-dim">&gt;</span> <span class="cursor"></span>`
    : `${prompt}<span class="cursor"></span>`;

const drawPanes = () => {
  const all = rects(root);
  const keep = new Set(all.map((r) => String(r.id)));
  for (const el of $$("[data-sp]", tabPanes)) if (!keep.has(el.dataset.sp!)) el.remove();
  for (const r of all) {
    let el = $(`[data-sp="${r.id}"]`, tabPanes) as HTMLElement | null;
    if (!el) {
      el = document.createElement("section");
      el.className = "pane sp";
      el.dataset.sp = String(r.id);
      el.innerHTML = `<header class="pane-head"><span class="pane-title"></span></header><pre class="pane-screen"></pre>`;
      el.addEventListener("click", () => ((focused = r.id), drawPanes()));
      // A new Pane grows out of the one it split from.
      el.style.cssText = `left:${r.x + r.w}%;top:${r.y}%;width:0;height:${r.h}%`;
      tabPanes.append(el);
      el.getBoundingClientRect();
    }
    el.style.cssText = `left:${r.x}%;top:${r.y}%;width:${r.w}%;height:${r.h}%`;
    el.classList.toggle("is-focused", r.id === focused);
    const title = r.agent ? `${mark(r.agent)}<span>${r.name}</span>` : `${mark("shell")}<span>zsh</span>`;
    const head = $(".pane-title", el);
    if (head.innerHTML !== title) {
      head.innerHTML = title;
      $(".pane-screen", el).innerHTML = bootScreen(r);
    }
  }
  const n = all.length;
  for (const b of $$<HTMLButtonElement>("[data-split]", splitter)) b.disabled = b.dataset.split === "close" ? n === 1 : n >= MAX;
};

function act(what: string, agent?: string, name?: string) {
  if (what === "start") root = replace(root, focused, (leaf) => ({ ...leaf, agent, name }))!;
  else if (what === "close") {
    const order = leaves(root).map((l) => l.id);
    const i = order.indexOf(focused);
    root = replace(root, focused, () => null) ?? { id: nextId++ };
    const left = leaves(root).map((l) => l.id);
    focused = left[Math.max(0, Math.min(i - 1, left.length - 1))];
  } else if (leaves(root).length < MAX) {
    const id = nextId++;
    root = replace(root, focused, (leaf) => ({ dir: what as "right" | "down", a: leaf, b: { id } }))!;
    focused = id;
  }
  drawPanes();
}
for (const [what, agent, name] of [["start", "claude", "Claude Code"], ["right"], ["start", "codex", "Codex"], ["down"], ["start", "opencode", "OpenCode"]] as const) act(what, agent, name);

// Until someone takes over, the Tab plays itself, as an arcade cabinet's attract mode would.
const ATTRACT: [string, string?, string?][] = [
  ["right"], ["start", "pi", "Pi"], ["down"], ["start", "goose", "Goose"], ["close"], ["close"],
  ["start", "grok", "Grok"], ["down"], ["start", "copilot", "Copilot"], ["close"], ["start", "opencode", "OpenCode"],
];
let attract = 0;
let quietUntil = 0;
if (!still)
  setInterval(() => {
    // Held while the pointer is on it, as someone about to click would want.
    if (view !== "panes" || Date.now() < quietUntil || document.hidden || splitter.matches(":hover")) return;
    const [what, agent, name] = ATTRACT[attract++ % ATTRACT.length];
    act(what, agent, name);
  }, 1700);
splitter.addEventListener("click", (e) => {
  const b = (e.target as Element).closest<HTMLButtonElement>("button");
  if (!b) return;
  quietUntil = Date.now() + 15_000;
  if (b.dataset.split) act(b.dataset.split);
  else if (b.dataset.start) act("start", b.dataset.start, b.dataset.name);
});

/* ---- Devices: the three ways to connect, cycling until one is picked ---- */

const methodTabs = $$<HTMLButtonElement>("[data-method]");
const pick = (id: string) => {
  net.dataset.active = id;
  for (const t of methodTabs) t.setAttribute("aria-selected", String(t.dataset.method === id));
};
pick("ssh");
let methodPicked = false;
let netVisible = false;
seen(net, (on) => (netVisible = on), 0.3);
for (const t of methodTabs)
  t.addEventListener("click", () => {
    methodPicked = true;
    pick(t.dataset.method!);
  });
if (!still)
  setInterval(() => {
    if (methodPicked || !netVisible || document.hidden) return;
    const i = methodTabs.findIndex((t) => t.getAttribute("aria-selected") === "true");
    pick(methodTabs[(i + 1) % methodTabs.length].dataset.method!);
  }, 4200);

/* ---- Showcase: one view of the app at a time, the Tabs advancing on their own ---- */

// Each Tab's progress bar is a CSS animation (index.css, "Showcase"); when it ends, the next
// Tab comes up. Hovering the showcase pauses it, leaving the screen pauses it, and picking a
// Tab or touching a panel stops it for good.
const showcase = $("[data-showcase]");
const showTabs = $$<HTMLButtonElement>("[data-show]", showcase);
const showCaption = $("[data-show-caption]");
let current = "agents";
let showVisible = true;
const sync = () => (view = showVisible ? current : "");
const show = (id: string) => {
  current = id;
  for (const t of showTabs) {
    const on = t.dataset.show === id;
    t.setAttribute("aria-selected", String(on));
    t.tabIndex = on ? 0 : -1;
  }
  showCaption.textContent = showTabs.find((t) => t.dataset.show === id)!.dataset.caption!;
  for (const panel of $$(".show-panel", showcase)) panel.toggleAttribute("data-shown", panel.id === `show-${id}`);
  sync();
};
const stopAdvancing = () => showcase.classList.remove("is-playing");
if (!still) showcase.classList.add("is-playing");
showcase.addEventListener("animationend", (e) => {
  if (!(e.target as Element).classList.contains("show-progress") || !showcase.classList.contains("is-playing")) return;
  const i = showTabs.findIndex((t) => t.dataset.show === current);
  show(showTabs[(i + 1) % showTabs.length].dataset.show!);
});
for (const t of showTabs) {
  t.addEventListener("click", () => {
    stopAdvancing();
    show(t.dataset.show!);
  });
  t.addEventListener("keydown", (e) => {
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    stopAdvancing();
    const next = showTabs[(showTabs.indexOf(t) + step + showTabs.length) % showTabs.length];
    next.focus();
    show(next.dataset.show!);
  });
}
// Clicking or typing into a view is taking it over.
$(".show-stage", showcase).addEventListener("pointerdown", stopAdvancing);
$(".show-stage", showcase).addEventListener("focusin", stopAdvancing);
seen(
  showcase,
  (on) => {
    showVisible = on;
    showcase.classList.toggle("is-paused", !on);
    sync();
  },
  0.15,
);

/* ---- Drive: Claude Code splits a Pane, starts Codex in it and reads its review ---- */

const drive = $("[data-drive]");
const lead = $("[data-drive-lead]");
const helperScreen = $("[data-drive-screen]");
const helperTitle = $("[data-drive-helper-title]");
type Beat = [at: number, where: "lead" | "helper" | "split" | "agent", html?: string];
const D = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const bash = (cmd: string) => `<span class="t-bold">● Bash(${D(cmd)})</span>`;
const out = (s: string) => `<span class="t-dim">  ⎿  ${D(s)}</span>`;
const SCRIPT: Beat[] = [
  [0.4, "lead", `<span class="t-prompt">&gt; Have a second agent review the ports form before I merge</span>`],
  [1.6, "lead", `● I'll open a Pane beside this one and start Codex there as a reviewer.`],
  [2.6, "lead", bash("condr pane split --direction right")],
  [3.1, "split"],
  [3.4, "lead", out('{"pane": 14}')],
  [4.4, "lead", bash("condr agent start reviewer --kind codex --pane 14")],
  [5.0, "agent"],
  [5.2, "helper", `${prompt}codex\n\n<span class="t-bold">&gt;_ OpenAI Codex</span>\n<span class="t-dim">   ~/code/condr · forward-port-form</span>\n`],
  [5.6, "lead", out('{"agent": "reviewer", "kind": "codex"}')],
  [6.6, "lead", bash('condr agent prompt reviewer "Review the diff on forward-port-form" --wait')],
  [7.2, "helper", `<span class="t-prompt">› Review the diff on forward-port-form</span>`],
  [8.4, "helper", `<span class="t-bold">• Ran</span> git diff main...forward-port-form --stat\n<span class="t-dim">  └ 6 files changed, 211 insertions(+), 19 deletions(-)</span>`],
  [10.2, "helper", `<span class="t-bold">• Explored</span>\n<span class="t-dim">  └ Read ports.rs, gui_state.rs</span>`],
  [12.0, "helper", `<span class="t-bold">Two findings:</span>\n1. ports.rs:142 keeps the form open after a failed forward.\n2. The local port field accepts 0.`],
  [12.6, "lead", out('{"agent": "reviewer", "state": "idle"}')],
  [13.6, "lead", bash("condr pane read 14 --lines 40")],
  [14.2, "lead", out("Two findings: 1. ports.rs:142 keeps the form open after a failed …")],
  [15.4, "lead", `● The reviewer found two problems. Fixing both now.`],
];
let driveTimers: number[] = [];
const resetDrive = () => {
  driveTimers.forEach(clearTimeout);
  driveTimers = [];
  lead.innerHTML = "";
  helperScreen.innerHTML = "";
  helperTitle.innerHTML = `${mark("shell")}<span>zsh</span><small>Pane 14</small>`;
  drive.classList.remove("is-split");
};
const playDrive = () => {
  resetDrive();
  for (const [at, where, html] of SCRIPT)
    driveTimers.push(
      window.setTimeout(() => {
        if (where === "split") return drive.classList.add("is-split");
        if (where === "agent") return (helperTitle.innerHTML = `${dot("working")}${mark("codex")}<span>reviewer · Codex</span><small>Pane 14</small>`);
        const el = where === "lead" ? lead : helperScreen;
        el.insertAdjacentHTML("beforeend", (el.innerHTML ? "\n" : "") + html);
        el.scrollTop = el.scrollHeight;
        if (where === "helper" && html!.includes("Two findings")) helperTitle.querySelector(".dot")!.className = "dot dot-idle";
      }, at * 1000),
    );
  driveTimers.push(window.setTimeout(playDrive, 22_000));
};
if (still) {
  // Without motion, the end of the exchange, all at once.
  drive.classList.add("is-split");
  lead.innerHTML = SCRIPT.filter(([, w]) => w === "lead").map(([, , h]) => h).join("\n");
  helperScreen.innerHTML = SCRIPT.filter(([, w]) => w === "helper").map(([, , h]) => h).join("\n");
  helperTitle.innerHTML = `${dot("idle")}${mark("codex")}<span>reviewer · Codex</span><small>Pane 14</small>`;
} else seen(drive, (on) => (on ? playDrive() : resetDrive()), 0.35);

/* ---- Screenshots resolve out of the dot matrix as they scroll in ---- */

if (!still)
  for (const el of $$(".phones figure")) {
    if (el.getBoundingClientRect().top < innerHeight) continue;
    el.classList.add("is-waiting");
    seen(
      el,
      (on) => {
        if (!on) return;
        el.classList.remove("is-waiting");
        el.classList.add("resolve");
      },
      0.2,
    );
  }

/* ---- Copy buttons ---- */

for (const b of $$<HTMLButtonElement>("[data-copy]"))
  b.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(b.dataset.copy!);
      b.dataset.copied = "";
      setTimeout(() => delete b.dataset.copied, 1600);
    } catch {
      // No clipboard access: select the command so it can be copied by hand.
      const code = b.parentElement!.querySelector("code")!;
      getSelection()?.selectAllChildren(code);
    }
  });
