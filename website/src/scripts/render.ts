// HTML for the parts of the simulated Session the page draws: a Pane's screen and the sidebar.
// Strings, no DOM, so the build writes the first frame and the browser redraws it from the
// same code.
import { DEVICES, KIND_NAME, WORKSPACES, elapsed, taskOf, type Agent, type AgentState, type Line, type Session } from "./session";

export const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

export const STATE_LABEL: Record<AgentState, string> = { working: "Working", blocked: "Blocked", done: "Done", error: "Error", idle: "Idle" };

/** An agent CLI's mark, tinted by CSS through a mask (the files are currentColor SVGs). */
export const mark = (kind: string) => (kind === "shell" ? `<i class="mark mark-shell" aria-hidden="true"></i>` : `<i class="mark mark-${kind}" aria-hidden="true"></i>`);

/** The state dot the app draws: filled for Working, Blocked and Done, a ring for Error and Idle. */
export const dot = (state: AgentState) => `<i class="dot dot-${state}" title="${STATE_LABEL[state]}"></i>`;

const line = ([text, tone]: Line) => (tone ? `<span class="t-${tone}">${esc(text)}</span>` : esc(text));

const SPIN = ["·", "✢", "✳", "✶", "✻", "✽", "✻", "✶", "✳", "✢"];
const BRAILLE = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/** What an agent CLI shows below its output while it works or waits. */
const live = (a: Agent, t: number): string => {
  const s = Math.max(0, Math.floor(t - a.since));
  const secs = s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${s % 60}s`;
  const frame = Math.floor(t * 8);
  if (a.state === "working") {
    if (a.def.kind === "claude") return `<span class="t-spin">${SPIN[frame % SPIN.length]} Working… </span><span class="t-dim">(${secs} · esc to interrupt)</span>`;
    if (a.def.kind === "codex") return `<span class="t-shimmer">• Working</span> <span class="t-dim">(${secs} • esc to interrupt)</span>`;
    if (a.def.kind === "opencode") return `<span class="t-accent">${BRAILLE[frame % BRAILLE.length]}</span> <span class="t-dim">Working</span>`;
    return "";
  }
  if (a.state === "blocked") {
    const cmd = a.detail.replace(/^Bash: /, "");
    const w = Math.max(cmd.length + 6, 40);
    const row = (s = "", tone = "") => `<span class="t-box">│</span> ${tone ? `<span class="t-${tone}">${esc(s.padEnd(w - 3))}</span>` : esc(s.padEnd(w - 3))}<span class="t-box">│</span>`;
    return [
      `<span class="t-box">╭${"─".repeat(w - 1)}╮</span>`,
      row("Bash command", "bold"),
      row(`  ${cmd}`),
      row(),
      row("Do you want to proceed?"),
      // The answer a visitor can click, as they would press 1 in the real CLI.
      `<span class="t-box">│</span> <button type="button" class="t-answer t-accent" data-answer="${a.def.id}">${esc("❯ 1. Yes".padEnd(w - 3))}</button><span class="t-box">│</span>`,
      row("  2. No, and tell Claude what to do differently", "dim"),
      `<span class="t-box">╰${"─".repeat(w - 1)}╯</span>`,
    ].join("\n");
  }
  return "";
};

/** A Pane's screen: the agent's output, then what it shows while it works or waits. */
export const screen = (a: Agent, t: number) => {
  const status = live(a, t);
  // An agent CLI leaves a blank line above its working line too; a shell's prompt follows its output.
  return a.lines.map(line).join("\n") + (status ? `${a.def.kind === "shell" ? "\n" : "\n\n"}${status}` : "");
};

/** Where a visitor types to the agent; home.ts sends it on Enter. */
const input = (a: Agent, placeholder = "") =>
  `<input class="pane-type" data-type="${a.def.id}" placeholder="${esc(placeholder)}" aria-label="Type to ${a.def.kind === "shell" ? "the shell" : KIND_NAME[a.def.kind]}" autocomplete="off" spellcheck="false">`;

/** The input line at the bottom of an agent's Pane. */
export const footer = (a: Agent) => {
  if (a.def.kind === "claude")
    return `<div class="pane-input"><span class="t-dim">&gt;</span> ${input(a, 'Try "add a test for the form"')}</div><div class="pane-hint t-dim">⏵⏵ accept edits on <span class="t-faint">(shift+tab to cycle)</span></div>`;
  if (a.def.kind === "codex") return `<div class="pane-input pane-input-codex"><span class="t-dim">›</span> ${input(a, "Ask Codex to do anything")}</div><div class="pane-hint t-dim">~/code/${a.def.workspace} · ${WORKSPACES[a.def.workspace].branch}</div>`;
  if (a.def.kind === "opencode") return `<div class="pane-input"><span class="t-dim">&gt;</span> ${input(a)}</div>`;
  return `<div class="pane-input pane-input-shell"><span class="t-accent">~/condr forward-port-form ❯</span> ${input(a)}</div>`;
};

/** The heading of a Pane: its state dot, the agent's mark and name. */
export const paneTitle = (a: Agent) =>
  `${a.def.kind === "shell" ? "" : dot(a.state)}${mark(a.def.kind)}<span>${a.def.kind === "shell" ? "Terminal" : KIND_NAME[a.def.kind]}</span>`;

const needs = (a: Agent) => a.state === "blocked" || a.state === "error";

const avatar = (ws: string) => `<i class="avatar" style="--c:${WORKSPACES[ws].color}">${ws[0].toUpperCase()}</i>`;

const agentRow = (a: Agent, t: number, focus?: string) =>
  `<li data-key="${a.def.id}"><button type="button" class="sb-agent${a.def.id === focus ? " is-current" : ""}" data-go="agent:${a.def.id}">${mark(a.def.kind)}<span class="sb-text"><b>${esc(taskOf(a).title)}</b></span>${dot(a.state)}<span class="sb-age">${elapsed(t - a.since)}</span></button></li>`;

/** A row at the top of the sidebar: its icon, its name and what sits at its end. */
const topRow = (ico: string, name: string, go: string, current = false, end = "") =>
  `<button type="button" class="sb-row${current ? " is-current" : ""}" data-go="${go}"><i class="ico ico-${ico}"></i><span>${name}</span>${end}</button>`;

/**
 * The left sidebar, kept to what a glance needs: Search and Tasks, who needs you, then each
 * Device's Workspaces, only the open one listing its agents. Every row is a button whose
 * `data-go` the window acts on (app.ts).
 */
export const sidebar = (s: Session, opts: { focus: string; agent?: string; tasks?: boolean }) => {
  const agents = s.agents.filter((a) => a.def.kind !== "shell");
  const waiting = agents.filter(needs);
  const parts: string[] = [
    `<div class="sb-top">${topRow("search", "Search", "search", false, `<kbd class="sb-keys" title="Shift twice">⇧⇧</kbd>`)}${topRow("tasks", "Tasks", "tasks", opts.tasks)}</div>`,
  ];
  if (waiting.length)
    parts.push(
      `<div class="sb-head">Needs you</div><ul class="sb-needs">${waiting
        .map((a) => `<li data-key="n-${a.def.id}"><button type="button" data-go="agent:${a.def.id}">${mark(a.def.kind)}<span class="sb-text"><b>${a.def.workspace} · ${a.def.device}</b><small>${esc(a.detail)}</small></span></button></li>`)
        .join("")}</ul>`,
    );
  for (const d of DEVICES) {
    parts.push(`<div class="sb-head" data-key="d-${d.name}">${"local" in d ? "Local" : d.name}</div><ul class="sb-spaces">`);
    for (const [ws, w] of Object.entries(WORKSPACES).filter(([, w]) => w.device === d.name)) {
      const mine = agents.filter((a) => a.def.workspace === ws);
      const open = ws === opts.focus && !opts.tasks;
      const c = (st: AgentState[]) => mine.filter((a) => st.includes(a.state)).length;
      const badges = (
        [
          [c(["blocked", "error"]), "blocked"],
          [c(["working"]), "working"],
          [c(["done"]), "done"],
        ] as const
      )
        .filter(([n]) => n)
        .map(([n, st]) => `<span class="sb-count">${dot(st)}${n}</span>`)
        .join("");
      parts.push(
        `<li data-key="w-${ws}"><button type="button" class="sb-space${open ? " is-current" : ""}" data-go="ws:${ws}">${avatar(ws)}<span class="sb-text"><b>${ws}</b>${open ? `<small>${w.branch}</small>` : ""}</span>${open ? "" : badges}</button>${
          open && mine.length ? `<ul class="sb-agents">${mine.map((a) => agentRow(a, s.t, opts.agent)).join("")}</ul>` : ""
        }</li>`,
      );
    }
    parts.push(`</ul>`);
  }
  return parts.join("");
};

const tools = `<span class="pane-tools"><button type="button" class="app-icon" data-go="zoom" title="Zoom"><i class="ico ico-expand"></i></button></span>`;

/** One agent's Pane: its heading, its screen and where to type to it. */
export const pane = (a: Agent, t: number, cls = "") =>
  `<section class="pane ${cls}" data-pane="${a.def.id}"><header class="pane-head"><span class="pane-title" data-title>${paneTitle(a)}</span>${tools}</header><pre class="pane-screen" data-screen>${screen(a, t)}</pre><div class="pane-foot">${footer(a)}</div></section>`;

export const workspaceAgents = (s: Session, ws: string) => s.agents.filter((a) => a.def.workspace === ws);

/** The open Workspace's Tab: its first agent large on the left, the rest stacked beside it. */
export const workspacePanes = (s: Session, ws: string, focus: string) => {
  const mine = workspaceAgents(s, ws);
  if (!mine.length)
    return `<section class="pane pane-main is-focused"><header class="pane-head"><span class="pane-title">${mark("shell")}<span>Terminal</span></span>${tools}</header><pre class="pane-screen"><span class="t-accent">~/code/${ws} ${WORKSPACES[ws].branch} ❯</span> <span class="cursor"></span></pre></section>`;
  return mine.map((a, i) => pane(a, s.t, `${i ? "pane-side" : "pane-main"}${a.def.id === focus ? " is-focused" : ""}`)).join("");
};

/** The one that is no Device: it lists whoever needs you, wherever they run. */
export const PHONE = "iPhone";

/** A Device's agents under its machine, or `quiet` when it has none. */
export const deviceAgents = (s: Session, device: string, quiet: string) =>
  s.agents
    .filter((a) => a.def.kind !== "shell" && (device === PHONE ? needs(a) : a.def.device === device))
    .map((a) => `<li>${dot(a.state)}${mark(a.def.kind)}<span>${esc(taskOf(a).title)}</span></li>`)
    .join("") || `<li class="node-quiet">${esc(quiet)}</li>`;
