// The Condr window in the showcase, brought to life: every `data-go` command, the views' own
// controls, typing to agents and shells, Search on Shift twice, and a notification when an agent
// elsewhere finishes or needs you. window.ts draws; this keeps the state and redraws what changed.
import { DEVICES, KIND_NAME, byId, send, taskOf, type Session } from "./session";
import { STATE_LABEL, paneTitle, screen, workspaceAgents } from "./render";
import { columns, termFoot, termHead } from "./tasks";
import { details, rows, visible } from "./graph";
import { FILES as CHANGED, diff, diffHead } from "./diff";
import { fill } from "../i18n/fill";
import type { Text } from "../i18n";
import { bodyClass, found, initial, items, kindOf, mainHtml, results, rightPanel, runShell, shellKey, side, strip, tabsOf, titleTabs, type Item, type Right } from "./window";

const $ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode) => root.querySelector<T>(sel)!;
const $$ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode) => [...root.querySelectorAll<T>(sel)];

interface Hooks {
  /** Moves rows keyed by data-key to where `update` puts them. */
  flip: (root: HTMLElement, update: () => void) => void;
  say: (text: string) => void;
}

export const mountWindow = (root: HTMLElement, s: Session, t: Text["demo"], hooks: Hooks) => {
  const w = initial(t);
  const body = $("[data-body]", root);
  const main = $("[data-main]", root);
  const right = $("[data-right]", root);
  const stripEl = $("[data-strip]", root);
  const sidebarEl = $("[data-sidebar]", root);
  const tabsEl = $("[data-tabs]", root);
  const palette = $("[data-palette]", root);
  const plInput = $<HTMLInputElement>("[data-pl-input]", root);
  const plList = $("[data-pl-list]", root);
  const toast = $("[data-toast]", root);
  let visible_ = true;
  let mainKey = "";
  let lastRight: Right = "files";

  /* ---- What redraws on its own: agents' screens, the Tabs, the sidebar, the Tasks page ---- */

  type Live = { id: string; screen: HTMLElement; title: HTMLElement; sig: string };
  let live: Live[] = [];
  const paneSig = (id: string) => {
    const a = byId(s, id);
    return `${a.lines.length}${a.state}${a.task}${a.custom?.title}${a.state === "working" ? Math.floor(s.t * 8) : ""}`;
  };
  const sessionSig = () => s.agents.map((a) => `${a.state}${a.task}${a.detail}${a.custom?.title ?? ""}`).join() + Math.floor(s.t / 30);

  let tabsHtml = "";
  let sideSig = "";
  let tk = { sig: "", term: "", foot: "", cols: {} as Record<string, string> };

  const drawLive = () => {
    for (const p of live) {
      const key = paneSig(p.id);
      if (key === p.sig) continue;
      p.sig = key;
      const a = byId(s, p.id);
      p.screen.innerHTML = screen(a, s.t);
      p.screen.scrollTop = p.screen.scrollHeight;
      p.title.innerHTML = paneTitle(a);
    }
  };
  const drawChrome = () => {
    const tabs = titleTabs(w, s);
    if (tabs !== tabsHtml) tabsEl.innerHTML = tabsHtml = tabs;
    const k = sessionSig() + w.ws + w.focus + w.page;
    if (k !== sideSig) {
      sideSig = k;
      hooks.flip(sidebarEl, () => (sidebarEl.innerHTML = side(w, s)));
    }
  };
  const drawTasks = () => {
    const board = main.querySelector<HTMLElement>("[data-tk-board]");
    if (!board) return;
    const k = sessionSig() + w.device + w.card + w.todos.length;
    if (k !== tk.sig) {
      tk.sig = k;
      hooks.flip(board, () => {
        for (const c of columns(s, w.todos, w.device, w.card)) {
          $(`[data-tk-n="${c.id}"]`, board).textContent = String(c.n);
          if (tk.cols[c.id] !== c.html) $(`[data-tk-col="${c.id}"]`, board).innerHTML = tk.cols[c.id] = c.html;
        }
      });
    }
    const a = byId(s, w.card);
    const key = paneSig(a.def.id);
    if (key !== tk.term) {
      tk.term = key;
      $("[data-tk-head]", main).innerHTML = termHead(a);
      $("[data-tk-title]", main).innerHTML = paneTitle(a);
      const scr = $("[data-tk-screen]", main);
      scr.innerHTML = screen(a, s.t);
      scr.scrollTop = scr.scrollHeight;
    }
    // The input is drawn once per agent, so typing in it is never interrupted.
    const foot = `${a.def.id}${a.state === "error"}`;
    if (foot !== tk.foot) $("[data-tk-foot]", main).innerHTML = termFoot(a), (tk.foot = foot);
  };

  const drawGraph = () => {
    const shown = visible(w);
    if (shown.length && !shown.some((c) => c.hash === w.commit)) w.commit = shown[0].hash;
    $("[data-gg-rows]", main).innerHTML = rows(w, w.commit);
    $("[data-gg-details]", main).innerHTML = shown.length ? details(w.commit) : "";
    for (const b of $$("[data-ref]", main)) b.classList.toggle("is-current", b.dataset.ref === w.ref);
    $<HTMLSelectElement>("[data-gg-ref]", main).value = w.ref;
  };
  const drawDiff = () => {
    const table = $("[data-df-table]", main);
    table.innerHTML = diff(CHANGED[w.file], w.split, new Set(w.open));
    table.classList.toggle("is-split", w.split);
    $("[data-df-head]", main).innerHTML = diffHead(CHANGED[w.file]);
    for (const b of $$("[data-df-mode]", main)) b.setAttribute("aria-pressed", String((b.dataset.dfMode === "split") === w.split));
    if (w.right === "changes") right.innerHTML = rightPanel(w);
  };

  /** Redraws the window after a command: the main area only when it shows something else. */
  const render = () => {
    const kind = kindOf(w);
    body.className = bodyClass(w);
    right.innerHTML = rightPanel(w);
    stripEl.innerHTML = strip(w);
    const key = `${w.page}|${w.ws}|${w.tab}|${kind}|${kind === "preview" ? JSON.stringify(w.preview) : ""}`;
    if (key !== mainKey) {
      mainKey = key;
      main.innerHTML = mainHtml(w, s);
      live = $$("[data-pane]", main).map((el) => ({ id: el.dataset.pane!, screen: $("[data-screen]", el), title: $("[data-title]", el), sig: "" }));
      tk = { sig: "", term: "", foot: "", cols: {} };
      for (const scr of $$(".pane-screen", main)) scr.scrollTop = scr.scrollHeight;
    } else if (kind === "diff") drawDiff();
    else if (kind === "graph") drawGraph();
    if (kind === "panes") {
      for (const p of $$("[data-pane]", main)) p.classList.toggle("is-focused", p.dataset.pane === w.focus);
      main.querySelector("[data-panes]")?.classList.toggle("is-zoomed", w.zoom);
    }
    drawLive();
    drawTasks();
    drawChrome();
  };

  const openWorkspace = (ws: string, agent?: string) => {
    if (ws !== w.ws) w.zoom = false;
    w.ws = ws;
    w.page = "tab";
    w.tab = 0;
    w.focus = agent ?? workspaceAgents(s, ws)[0]?.def.id ?? "";
  };
  const openTab = (kind: string) => {
    w.page = "tab";
    w.tab = tabsOf(w).indexOf(kind as never);
  };

  /** Acts on a `data-go` command: `ws:condr`, `agent:stats`, `tab:1`, `right:files`, `file:<path>`… */
  const go = (cmd: string) => {
    const at = cmd.indexOf(":");
    const k = at < 0 ? cmd : cmd.slice(0, at);
    const v = at < 0 ? "" : cmd.slice(at + 1);
    closePalette();
    if (k === "ws") openWorkspace(v);
    else if (k === "agent") openWorkspace(byId(s, v).def.workspace, v);
    else if (k === "tasks") w.page = "tasks";
    else if (k === "tab") (w.page = "tab"), (w.tab = +v);
    else if (k === "newtab") {
      const added = (w.added[w.ws] ??= []);
      if (added.filter((t) => t === "shell").length >= 3) return hooks.say(t.tab_limit);
      added.push("shell");
      w.page = "tab";
      w.tab = tabsOf(w).length - 1;
    } else if (k === "right") w.right = w.right === v ? "" : (lastRight = v as Right);
    else if (k === "panel") w.right = w.right ? "" : lastRight;
    else if (k === "left") w.left = !w.left;
    else if (k === "search") return openPalette();
    else if (k === "zoom") w.zoom = !w.zoom;
    else if (k === "file") {
      w.preview[w.ws] = v;
      if (!tabsOf(w).includes("preview")) (w.added[w.ws] ??= []).push("preview");
      openTab("preview");
    } else if (k === "diff") {
      w.file = +v;
      w.open = [];
      if (w.ws !== "condr") openWorkspace("condr");
      openTab("diff");
    } else if (k === "graph") {
      if (v) Object.assign(w, { commit: v, ref: "", author: "", text: "" });
      if (w.ws !== "admin-dashboard") openWorkspace("admin-dashboard");
      openTab("graph");
    } else if (k === "commit") w.hist = w.hist === v ? "" : v;
    else if (k === "try") return tryIt(v);
    render();
  };

  /** The hint strip's suggestions: each shows one thing to try and hands over the keyboard. */
  /** Puts the window in the state a showcase Tab stands for. */
  const view = (id: string) => {
    closePalette();
    if (id === "agents") Object.assign(w, { left: true, right: "" }), openWorkspace("condr", "claude");
    else if (id === "tasks") Object.assign(w, { page: "tasks", left: true, right: "" });
    else if (id === "graph") Object.assign(w, { left: false, right: "" }), openWorkspace("admin-dashboard"), openTab("graph");
    else if (id === "diff") Object.assign(w, { left: false, right: "changes" }), openWorkspace("condr"), openTab("diff");
    render();
  };

  /** The view a hint acts on; the visitor may have taken the window somewhere else since. */
  const HINT_VIEW: Record<string, string> = { todo: "tasks", device: "tasks", branch: "graph", ggtext: "graph", ggkeys: "graph", split: "diff", fold: "diff" };

  const tryIt = (what: string) => {
    const need = HINT_VIEW[what];
    if (need && kindOf(w) !== need) view(need);
    const focus = (sel: string) => main.querySelector<HTMLElement>(sel)?.focus({ preventScroll: true });
    if (what === "type") {
      if (kindOf(w) !== "panes") go(`agent:${w.focus || "claude"}`);
      (main.querySelector<HTMLElement>(`[data-type="${w.focus}"]`) ?? main.querySelector<HTMLElement>("[data-type]"))?.focus({ preventScroll: true });
    } else if (what === "needs") {
      const a = s.agents.find((a) => a.state === "blocked" || a.state === "error");
      if (!a) return hooks.say(t.nobody_needs_you);
      go(`agent:${a.def.id}`);
      main.querySelector<HTMLElement>(`[data-pane="${a.def.id}"] [data-answer]`)?.focus({ preventScroll: true });
    } else if (what === "card") {
      const a = s.agents.find((a) => a.state === "blocked" || a.state === "error") ?? s.agents[0];
      w.card = a.def.id;
      w.page = "tasks";
      render();
    } else if (what === "todo") focus("[data-tk-new] input");
    else if (what === "device") {
      const all = ["all", ...DEVICES.map((d) => d.name)];
      w.device = all[(all.indexOf(w.device) + 1) % all.length];
      $<HTMLSelectElement>("[data-tk-device]", main).value = w.device;
      drawTasks();
    } else if (what === "branch") {
      w.ref = w.ref === "feat/statistics" ? "" : "feat/statistics";
      drawGraph();
    } else if (what === "ggtext") focus("[data-gg-text]");
    else if (what === "ggkeys") focus(".gg-scroll");
    else if (what === "split") (w.split = !w.split), drawDiff();
    else if (what === "fold") {
      w.open = CHANGED[w.file].entries.flatMap((e, i) => (typeof e !== "string" && "fold" in e ? [i] : []));
      drawDiff();
    }
  };

  /* ---- Search ---- */

  let plItems: Item[] = [];
  let plSel = 0;
  const drawPalette = () => {
    plItems = found(items(w, s), plInput.value);
    plSel = Math.min(plSel, Math.max(plItems.length - 1, 0));
    plList.innerHTML = results(plItems, plSel);
  };
  const openPalette = () => {
    palette.hidden = false;
    plInput.value = "";
    plSel = 0;
    drawPalette();
    plInput.focus({ preventScroll: true });
  };
  function closePalette() {
    if (palette.hidden) return;
    palette.hidden = true;
  }
  // Shift pressed twice, as in the app, while the window shows and nothing else takes the keys.
  let lastShift = 0;
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !palette.hidden) return closePalette();
    if (e.key !== "Shift" || e.repeat) return void (lastShift = 0);
    if (!visible_ || (e.target as Element).closest?.("input, textarea, select")) return;
    if (Date.now() - lastShift < 400) (lastShift = 0), openPalette();
    else lastShift = Date.now();
  });

  /* ---- Notifications: an agent elsewhere finished or needs you ---- */

  const was = new Map(s.agents.map((a) => [a.def.id, a.state]));
  let toastTimer = 0;
  // One notification at a time, then a quiet spell, so the window is not always covered.
  let quietUntil = 0;
  const notify = () => {
    for (const a of s.agents) {
      const before = was.get(a.def.id);
      was.set(a.def.id, a.state);
      if (a.def.kind === "shell" || before === a.state || !["blocked", "error", "done"].includes(a.state)) continue;
      // An agent on screen needs no notification.
      if ((kindOf(w) === "panes" && a.def.workspace === w.ws) || Date.now() < quietUntil) continue;
      quietUntil = Date.now() + 25000;
      toast.dataset.go = `agent:${a.def.id}`;
      toast.innerHTML = `<img src="/condr.svg" alt="" width="16" height="16"><span class="sb-text"><b>${KIND_NAME[a.def.kind]} · ${a.def.workspace}</b><small>${a.state === "done" ? `Done: ${taskOf(a).title}` : `${STATE_LABEL[a.state]}: ${a.detail}`}</small></span>`;
      toast.hidden = false;
      clearTimeout(toastTimer);
      toastTimer = window.setTimeout(() => (toast.hidden = true), 5000);
    }
  };

  /* ---- Events: one listener of each kind for the whole window ---- */

  root.addEventListener("click", (e) => {
    const t = e.target as Element;
    if (t === palette) return closePalette();
    const goEl = t.closest<HTMLElement>("[data-go]");
    if (goEl) {
      if (goEl === toast) toast.hidden = true;
      return go(goEl.dataset.go!);
    }
    const card = t.closest<HTMLElement>("[data-card]")?.dataset.card;
    if (card) return (w.card = card), drawTasks();
    const ref = t.closest<HTMLElement>("[data-ref]")?.dataset.ref;
    if (ref !== undefined) return (w.ref = w.ref === ref ? "" : ref), drawGraph();
    const hash = t.closest<HTMLElement>("[data-hash]")?.dataset.hash;
    if (hash) return (w.commit = hash), drawGraph();
    const mode = t.closest<HTMLElement>("[data-df-mode]")?.dataset.dfMode;
    if (mode) return (w.split = mode === "split"), drawDiff();
    const fold = t.closest<HTMLElement>("[data-fold]")?.dataset.fold;
    if (fold) return w.open.push(+fold), drawDiff();
    // A click in an agent's Pane focuses it and its input, as a terminal takes the keyboard.
    const paneEl = t.closest<HTMLElement>("[data-panes] [data-pane]");
    if (paneEl && w.focus !== paneEl.dataset.pane) {
      w.focus = paneEl.dataset.pane!;
      render();
    }
    if (!t.closest("button, input, a")) t.closest(".pane")?.querySelector<HTMLInputElement>("input")?.focus({ preventScroll: true });
  });
  root.addEventListener("change", (e) => {
    const t = e.target as HTMLSelectElement;
    if (t.matches("[data-tk-device]")) (w.device = t.value), drawTasks();
    else if (t.matches("[data-gg-ref]")) (w.ref = t.value), drawGraph();
    else if (t.matches("[data-gg-author]")) (w.author = t.value), drawGraph();
  });
  root.addEventListener("input", (e) => {
    const t = e.target as HTMLInputElement;
    if (t.matches("[data-gg-text]")) (w.text = t.value), drawGraph();
    else if (t === plInput) (plSel = 0), drawPalette();
  });
  root.addEventListener("submit", (e) => {
    e.preventDefault();
    const input = (e.target as HTMLElement).querySelector("input")!;
    const title = input.value.trim();
    if (!title) return;
    w.todos.unshift({ title, device: w.device === "all" ? DEVICES[0].name : w.device });
    if (w.todos.length > 6) w.todos.pop();
    input.value = "";
    drawTasks();
  });
  root.addEventListener("keydown", (e) => {
    const t = e.target as HTMLElement;
    if (t === plInput) {
      const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
      if (step) {
        e.preventDefault();
        plSel = (plSel + step + plItems.length) % Math.max(plItems.length, 1);
        plList.innerHTML = results(plItems, plSel);
      } else if (e.key === "Enter" && plItems[plSel]) go(plItems[plSel].go);
      return;
    }
    if (e.key !== "Enter" || e.isComposing) {
      if (t.matches(".gg-scroll") && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
        e.preventDefault();
        const shown = $$("[data-hash]", main).map((r) => r.dataset.hash!);
        w.commit = shown[Math.max(0, Math.min(shown.indexOf(w.commit) + (e.key === "ArrowDown" ? 1 : -1), shown.length - 1))] ?? w.commit;
        drawGraph();
        main.querySelector(".gg-row.is-selected")?.scrollIntoView({ block: "nearest" });
      }
      return;
    }
    const input = t as HTMLInputElement;
    const text = input.value?.trim().slice(0, 120);
    if (!text) return;
    if (input.dataset.type) {
      const a = byId(s, input.dataset.type);
      send(s, a, text, a.def.kind === "shell" ? w.t.shell_reply : fill(w.t.agent_reply, { agent: KIND_NAME[a.def.kind] }));
    }
    else if (input.matches("[data-shell]")) {
      const key = shellKey(w);
      const lines = text === "clear" ? [] : [...(w.shells[key] ?? []), `<span class="t-accent">❯</span> ${text.replace(/&/g, "&amp;").replace(/</g, "&lt;")}`, ...runShell(w, s, text)];
      w.shells[key] = lines.slice(-60);
      const scr = $("[data-shell-screen]", main);
      scr.innerHTML = w.shells[key].join("\n");
      scr.scrollTop = scr.scrollHeight;
    } else return;
    input.value = "";
  });

  return {
    go,
    view,
    /** Called every frame of the Session while the window is on screen. */
    tick() {
      drawLive();
      drawTasks();
      drawChrome();
      notify();
    },
    show(on: boolean) {
      visible_ = on;
      if (!on) closePalette();
    },
  };
};
