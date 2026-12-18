// The Condr window the showcase runs, as HTML strings: the title bar and its Tabs, the left
// sidebar, the open Workspace's Tab or the Tasks page, the right sidebar's Files, Changes and
// History, and Search. Every control carries a `data-go` command that app.ts acts on. The build
// writes the first frame from it and the browser redraws from the same code.
import { DEVICES, KIND_NAME, WORKSPACES, byId, taskOf, type Session } from "./session";
import { dot, esc, mark, pane, paneTitle, screen, sidebar, workspaceAgents, workspacePanes } from "./render";
import { COLUMNS, TODOS, columns, termFoot, termHead, type Todo } from "./tasks";
import { AUTHORS, REFS, details, rows } from "./graph";
import { FILES as CHANGED, changes, diff, diffHead, highlight, newSide } from "./diff";
import { FILES, HISTORY } from "./repo";

export type TabKind = "panes" | "diff" | "preview" | "graph" | "shell";
export type Right = "" | "files" | "changes" | "history";

/** Everything the window shows, and what each of its views has picked. */
export interface Win {
  ws: string;
  page: "tab" | "tasks";
  tab: number;
  /** Tabs opened in each Workspace past its own: Terminals and a Preview. */
  added: Record<string, TabKind[]>;
  left: boolean;
  right: Right;
  /** The agent whose Pane has focus. */
  focus: string;
  zoom: boolean;
  /** The file each Workspace's Preview shows. */
  preview: Record<string, string>;
  /** The commit History has open. */
  hist: string;
  todos: Todo[];
  device: string;
  card: string;
  ref: string;
  author: string;
  text: string;
  commit: string;
  file: number;
  split: boolean;
  open: number[];
  /** What each Terminal Tab printed, by Workspace and Tab. */
  shells: Record<string, string[]>;
}

// The Tabs each Workspace starts with; the agents' Tab first.
const BASE: Record<string, TabKind[]> = { condr: ["panes", "diff", "preview"], "admin-dashboard": ["panes", "graph"] };

export const initial = (): Win => ({
  ws: "condr",
  page: "tab",
  tab: 0,
  added: {},
  left: true,
  right: "",
  focus: "claude",
  zoom: false,
  preview: {},
  hist: "",
  todos: [...TODOS],
  device: "all",
  card: "stats",
  ref: "",
  author: "",
  text: "",
  commit: "86aaf317",
  file: 0,
  split: false,
  open: [],
  shells: {},
});

export const tabsOf = (w: Win) => [...(BASE[w.ws] ?? ["panes"]), ...(w.added[w.ws] ?? [])];
export const kindOf = (w: Win) => (w.page === "tasks" ? "tasks" : (tabsOf(w)[w.tab] ?? "panes"));
/** The showcase Tab that matches what the window shows. */
export const viewOf = (w: Win) => ({ tasks: "tasks", graph: "graph", diff: "diff" })[kindOf(w) as string] ?? "agents";
export const previewPath = (w: Win) => w.preview[w.ws] ?? (w.ws === "condr" ? CHANGED[0].path : "README.md");

const NAMES: Record<string, string> = { diff: "Diff", preview: "Preview", graph: "Git Graph", shell: "Terminal" };
const RIGHTS: [Right, string][] = [
  ["files", "Files"],
  ["changes", "Changes"],
  ["history", "History"],
];

export const titleTabs = (w: Win, s: Session) => {
  if (w.page === "tasks") return `<span class="app-tab is-active"><i class="ico ico-tasks"></i>Tasks</span>`;
  const first = workspaceAgents(s, w.ws)[0];
  return (
    tabsOf(w)
      .map((k, i) => {
        const name = k === "panes" ? (first ? `${dot(first.state)}${KIND_NAME[first.def.kind]}` : "Terminal") : NAMES[k];
        return `<button type="button" class="app-tab${i === w.tab ? " is-active" : ""}" data-go="tab:${i}">${i + 1}&nbsp; ${name}</button>`;
      })
      .join("") + `<button type="button" class="app-icon" data-go="newtab" title="New Tab"><i class="ico ico-plus"></i></button>`
  );
};

export const bodyClass = (w: Win) => `app-body${w.left ? "" : " no-left"}${w.right ? " has-right" : ""}`;
export const strip = (w: Win) =>
  RIGHTS.map(([id, name]) => `<button type="button" class="app-icon${w.right === id ? " is-on" : ""}" data-go="right:${id}" title="${name}"><i class="ico ico-${id}"></i></button>`).join("");
export const side = (w: Win, s: Session) => sidebar(s, { focus: w.ws, agent: w.focus, tasks: w.page === "tasks" });

/* ---- The main area: the Tasks page or one of the open Workspace's Tabs ---- */

const select = (attr: string, label: string, options: [string, string][], value: string, icon = "") =>
  `<label class="tk-select">${icon}<select ${attr} aria-label="${label}">${options.map(([v, t]) => `<option value="${v}"${v === value ? " selected" : ""}>${t}</option>`).join("")}</select><i class="ico ico-chevron"></i></label>`;

const tasksPage = (w: Win, s: Session) => {
  const a = byId(s, w.card);
  const cols = columns(s, w.todos, w.device, w.card);
  return `<div class="tk-body">
    <div class="tk-bar">${select("data-tk-device", "Show the tasks of", [["all", "All Devices"], ...DEVICES.map((d): [string, string] => [d.name, "local" in d ? "Local" : d.name])], w.device, `<i class="ico ico-filter"></i>`)}</div>
    <div class="tk-board" data-tk-board>${COLUMNS.map(
      ([id, name, st], i) =>
        `<section class="tk-col"><header>${dot(st)}<b>${name}</b><span class="tk-n" data-tk-n="${id}">${cols[i].n}</span></header>${
          id === "todo" ? `<form class="tk-new" data-tk-new><input name="title" placeholder="+ New task" aria-label="New task" autocomplete="off" maxlength="60"></form>` : ""
        }<div class="tk-cards" data-tk-col="${id}">${cols[i].html}</div></section>`,
    ).join("")}</div>
    <div class="tk-term">
      <header class="tk-term-head" data-tk-head>${termHead(a)}</header>
      <section class="pane is-focused"><header class="pane-head"><span class="pane-title" data-tk-title>${paneTitle(a)}</span></header><pre class="pane-screen" data-tk-screen>${screen(a, s.t)}</pre><div class="pane-foot" data-tk-foot>${termFoot(a)}</div></section>
    </div>
  </div>`;
};

const graphPage = (w: Win) => `<div class="gg-body">
  <nav class="gg-refs" aria-label="Branches and tags">${Object.entries(REFS)
    .map(
      ([group, refs]) =>
        `<div class="sb-head">${group}</div><ul>${refs.map((r) => `<li><button type="button" class="${r === w.ref ? "is-current" : ""}" data-ref="${r}"><i class="ico ${group === "Tags" ? "ico-tag" : "ico-branch"}"></i>${r}</button></li>`).join("")}</ul>`,
    )
    .join("")}</nav>
  <div class="gg-main">
    <div class="gg-filters">
      <label class="gg-search"><i class="ico ico-search"></i><input data-gg-text placeholder="Text or hash" aria-label="Filter by text or hash" autocomplete="off" spellcheck="false" value="${esc(w.text)}"></label>
      ${select("data-gg-ref", "Branch", [["", "Branch"], ...Object.values(REFS).flat().map((r): [string, string] => [r, r])], w.ref)}
      ${select("data-gg-author", "User", [["", "User"], ...AUTHORS.map((a): [string, string] => [a, a])], w.author)}
    </div>
    <div class="gg-scroll" tabindex="0" aria-label="Commits; arrow keys move the selection">
      <table class="gg-table"><colgroup><col><col class="gg-c-author"><col class="gg-c-date"><col class="gg-c-hash"></colgroup>
        <thead><tr><th>Subject</th><th>Author</th><th>Date</th><th>Hash</th></tr></thead>
        <tbody data-gg-rows>${rows(w, w.commit)}</tbody>
      </table>
    </div>
  </div>
  <aside class="gg-details" data-gg-details>${details(w.commit)}</aside>
</div>`;

const diffPane = (w: Win) => `<section class="pane df-pane is-focused">
  <header class="pane-head">
    <span class="pane-title df-head" data-df-head>${diffHead(CHANGED[w.file])}</span>
    <span class="df-modes" role="group" aria-label="Diff layout"><button type="button" data-df-mode="unified" aria-pressed="${!w.split}">Unified</button><button type="button" data-df-mode="split" aria-pressed="${w.split}">Split</button></span>
  </header>
  <div class="df-scroll"><table class="df-table${w.split ? " is-split" : ""}" data-df-table>${diff(CHANGED[w.file], w.split, new Set(w.open))}</table></div>
</section>`;

// Markdown, as much of it as the demo's READMEs use: headings, lists, indented code, paragraphs.
const markdown = (text: string) =>
  text
    .split(/\n{2,}/)
    .map((block) => {
      const inline = (t: string) => esc(t).replace(/`([^`]+)`/g, "<code>$1</code>");
      const h = block.match(/^(#{1,3}) (.*)$/);
      if (h) return `<h${h[1].length}>${inline(h[2])}</h${h[1].length}>`;
      if (block.startsWith("    ")) return `<pre>${esc(block.replace(/^ {4}/gm, ""))}</pre>`;
      if (block.startsWith("- ")) return `<ul>${block.split("\n").map((l) => `<li>${inline(l.slice(2))}</li>`).join("")}</ul>`;
      return `<p>${inline(block)}</p>`;
    })
    .join("");

/** A file as Preview shows it: Markdown rendered, code with its line numbers. */
export const preview = (ws: string, path: string) => {
  const text = FILES[ws]?.[path];
  if (text === undefined) return `<p class="pv-none">This demo has no copy of ${esc(path)}.</p>`;
  if (path.endsWith(".md")) return `<div class="pv-md">${markdown(text)}</div>`;
  const { start, lines } = text ? { start: 1, lines: text.split("\n") as (string | number)[] } : newSide(path);
  let n = start;
  const out = lines.map((l) => {
    if (typeof l === "number") return (n += l), `<tr class="df-gap"><td colspan="2"><span>⋯ ${l} lines</span></td></tr>`;
    return `<tr><td>${n++}</td><td>${highlight(l)}</td></tr>`;
  });
  return `<table class="df-table pv-code"><colgroup><col class="df-n"><col></colgroup><tbody>${out.join("")}</tbody></table>`;
};

const previewPane = (w: Win) =>
  `<section class="pane is-focused pv-pane"><header class="pane-head"><span class="pane-title"><i class="ico ico-files"></i><b>${esc(previewPath(w))}</b></span><span class="pv-mode">Preview</span></header><div class="df-scroll">${preview(w.ws, previewPath(w))}</div></section>`;

export const shellKey = (w: Win) => `${w.ws}:${w.tab}`;
const prompt = (ws: string) => `<span class="t-accent">~/code/${ws} ❯</span>`;
const shellPane = (w: Win) =>
  `<section class="pane is-focused"><header class="pane-head"><span class="pane-title">${mark("shell")}<span>zsh</span></span></header><pre class="pane-screen" data-shell-screen>${(w.shells[shellKey(w)] ?? [`<span class="t-dim">Try ls, git status, git log or condr ls.</span>`]).join("\n")}</pre><div class="pane-foot"><div class="pane-input pane-input-shell">${prompt(w.ws)}<input class="pane-type" data-shell aria-label="Type to the shell" autocomplete="off" spellcheck="false"></div></div></section>`;

/** What a Terminal Tab prints for a command: a few that read the demo's Workspace, and an honest answer for the rest. */
export const runShell = (w: Win, s: Session, cmd: string): string[] => {
  const files = Object.keys(FILES[w.ws] ?? {});
  const changed = w.ws === "condr" ? CHANGED.map((f) => f.path) : [];
  const out = (lines: string[], tone = "") => lines.map((l) => (tone ? `<span class="t-${tone}">${esc(l)}</span>` : esc(l)));
  const [head, ...rest] = cmd.split(/\s+/);
  const word = `${head} ${rest[0] ?? ""}`.trim();
  if (head === "help") return out(["ls, pwd, git status, git log, condr ls, echo and clear work here."], "dim");
  if (head === "pwd") return out([`/Users/you/code/${w.ws}`]);
  if (head === "ls") return out([[...new Set(files.map((f) => f.split("/")[0]))].sort().join("  ")]);
  if (head === "echo") return out([rest.join(" ")]);
  if (word === "git status")
    return [
      ...out([`On branch ${WORKSPACES[w.ws].branch}`]),
      ...(changed.length ? [...out(["Changes not staged for commit:"]), ...out(changed.map((p) => `\tmodified:   ${p}`), "err")] : out(["nothing to commit, working tree clean"])),
    ];
  if (word === "git log") return (HISTORY[w.ws] ?? []).map((c) => `<span class="t-warn">${c.hash.slice(0, 7)}</span> ${esc(c.subject)}`);
  if (word === "condr ls")
    return workspaceAgents(s, w.ws)
      .filter((a) => a.def.kind !== "shell")
      .map((a) => `${esc(a.def.id.padEnd(8))} ${esc(KIND_NAME[a.def.kind].padEnd(12))} <span class="t-${a.state === "working" ? "warn" : a.state === "done" ? "ok" : a.state === "idle" ? "dim" : "err"}">${a.state}</span>  ${esc(taskOf(a).title)}`);
  return out([`${head}: this shell is simulated on condr.dev. In Condr it is your own shell. Try help.`], "dim");
};

export const mainHtml = (w: Win, s: Session) => {
  const k = kindOf(w);
  if (k === "tasks") return tasksPage(w, s);
  if (k === "graph") return graphPage(w);
  if (k === "diff") return `<div class="df-panes">${pane(byId(s, "claude"), s.t)}${diffPane(w)}</div>`;
  if (k === "preview") return previewPane(w);
  if (k === "shell") return shellPane(w);
  return `<div class="app-panes${w.zoom ? " is-zoomed" : ""}" data-panes data-n="${workspaceAgents(s, w.ws).length}">${workspacePanes(s, w.ws, w.focus)}</div>`;
};

/* ---- The right sidebar: Files, Changes and History of the open Workspace ---- */

const fileRow = (path: string, current: boolean, depth = 0) => {
  const cut = path.lastIndexOf("/");
  return `<li><button type="button" class="rs-file${current ? " is-current" : ""}" data-go="file:${esc(path)}" style="--d:${depth}"><i class="ico ico-file"></i><span>${esc(path.slice(cut + 1))}</span></button></li>`;
};

export const rightPanel = (w: Win) => {
  const name = RIGHTS.find(([id]) => id === w.right)?.[1] ?? "";
  if (w.right === "files") {
    // A tree: each folder once, its files under it.
    const seen = new Set<string>();
    const items = Object.keys(FILES[w.ws] ?? {})
      .sort((a, b) => (a.includes("/") === b.includes("/") ? a.localeCompare(b) : a.includes("/") ? -1 : 1))
      .flatMap((p) => {
        const parts = p.split("/");
        const dirs = parts.slice(0, -1).flatMap((d, i) => {
          const key = parts.slice(0, i + 1).join("/");
          if (seen.has(key)) return [];
          seen.add(key);
          return [`<li><span class="rs-dir" style="--d:${i}"><i class="ico ico-chevron"></i>${esc(d)}</span></li>`];
        });
        return [...dirs, fileRow(p, kindOf(w) === "preview" && previewPath(w) === p, parts.length - 1)];
      });
    return `<div class="sb-head">${name}</div><ul class="rs-list">${items.join("")}</ul>`;
  }
  if (w.right === "changes")
    return `<div class="sb-head">${name}${w.ws === "condr" ? ` <span class="tk-n">${CHANGED.length}</span>` : ""}</div>${
      w.ws === "condr" ? `<ul class="rs-list">${changes(kindOf(w) === "diff" ? w.file : -1)}</ul>` : `<p class="rs-empty">No changes</p>`
    }`;
  if (w.right === "history") {
    const list = HISTORY[w.ws] ?? [];
    return `<div class="sb-head">${name}</div>${
      list.length
        ? `<ul class="rs-list">${list
            .map((c) => {
              const open = c.hash === w.hist;
              return `<li><button type="button" class="rs-commit${open ? " is-current" : ""}" data-go="commit:${c.hash}"><span class="sb-text"><b>${esc(c.subject)}</b><small>${c.author} · ${c.date.slice(5)}</small></span></button>${
                open
                  ? `<ul class="rs-sub">${c.files.map((p) => fileRow(p, false, 1)).join("")}${w.ws === "admin-dashboard" ? `<li><button type="button" class="rs-link" data-go="graph:${c.hash}"><i class="ico ico-branch"></i>Show in Git Graph</button></li>` : ""}</ul>`
                  : ""
              }</li>`;
            })
            .join("")}</ul>`
        : `<p class="rs-empty">No commits yet</p>`
    }`;
  }
  return "";
};

/* ---- Search: Workspaces, agents, the open Workspace's files and the window's actions ---- */

export interface Item {
  label: string;
  hint: string;
  go: string;
  icon: string;
}

export const items = (w: Win, s: Session): Item[] => [
  ...Object.entries(WORKSPACES).map(([ws, d]) => ({ label: ws, hint: `Workspace · ${d.device === DEVICES[0].name ? "Local" : d.device}`, go: `ws:${ws}`, icon: `<i class="avatar" style="--c:${d.color}">${ws[0].toUpperCase()}</i>` })),
  ...s.agents.filter((a) => a.def.kind !== "shell").map((a) => ({ label: taskOf(a).title, hint: `${KIND_NAME[a.def.kind]} · ${a.def.workspace}`, go: `agent:${a.def.id}`, icon: mark(a.def.kind) })),
  ...Object.keys(FILES[w.ws] ?? {}).map((p) => ({ label: p.split("/").pop()!, hint: p, go: `file:${p}`, icon: `<i class="ico ico-file"></i>` })),
  { label: "Tasks", hint: "Every agent on one board", go: "tasks", icon: `<i class="ico ico-tasks"></i>` },
  { label: "Git Graph", hint: "admin-dashboard", go: "graph", icon: `<i class="ico ico-branch"></i>` },
  ...RIGHTS.map(([id, name]) => ({ label: name, hint: "Right sidebar", go: `right:${id}`, icon: `<i class="ico ico-${id}"></i>` })),
  { label: "New Tab", hint: "A shell in this Workspace", go: "newtab", icon: `<i class="ico ico-plus"></i>` },
  { label: "Toggle Left Sidebar", hint: "Window", go: "left", icon: `<i class="ico ico-sidebar"></i>` },
];

export const found = (all: Item[], query: string) => {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  return all.filter((it) => words.every((q) => `${it.label} ${it.hint}`.toLowerCase().includes(q))).slice(0, 9);
};

export const results = (list: Item[], selected: number) =>
  list.map((it, i) => `<li><button type="button" class="${i === selected ? "is-current" : ""}" data-go="${esc(it.go)}">${it.icon}<span class="sb-text"><b>${esc(it.label)}</b><small>${esc(it.hint)}</small></span></button></li>`).join("") ||
  `<li class="rs-empty">Nothing matches</li>`;

/** The whole window, for its first frame. */
export const frame = (w: Win, s: Session) => `<div class="app-bar">
  <div class="app-bar-side"><span class="lights"><i class="light light-close"></i><i class="light light-min"></i><i class="light light-max"></i></span><span class="app-name"><img src="/condr.svg" alt="" width="16" height="16">Condr</span><button type="button" class="app-icon" data-go="left" title="Toggle Left Sidebar"><i class="ico ico-sidebar"></i></button></div>
  <div class="app-tabs" data-tabs>${titleTabs(w, s)}</div>
  <div class="app-bar-end"><button type="button" class="app-icon" data-go="panel" title="Toggle Right Sidebar"><i class="ico ico-panel"></i></button></div>
</div>
<div class="${bodyClass(w)}" data-body>
  <aside class="app-sidebar" data-sidebar>${side(w, s)}</aside>
  <div class="app-main" data-main>${mainHtml(w, s)}</div>
  <aside class="app-right" data-right>${rightPanel(w)}</aside>
  <nav class="app-strip" data-strip>${strip(w)}</nav>
</div>
<div class="app-palette" data-palette hidden><div class="pl-box" role="dialog" aria-label="Search"><label class="gg-search"><i class="ico ico-search"></i><input data-pl-input placeholder="Search Workspaces, agents, files and actions" aria-label="Search" autocomplete="off" spellcheck="false"></label><ul class="pl-list" data-pl-list></ul></div></div>
<button type="button" class="app-toast" data-toast hidden></button>`;
