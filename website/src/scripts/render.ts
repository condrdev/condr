// HTML for the parts of the simulated Session the page draws: a Pane's screen and the sidebar.
// Strings, no DOM, so the build writes the first frame and the browser redraws it from the
// same code.
import { DEVICES, KIND_NAME, WORKSPACES, elapsed, type Agent, type AgentState, type Line, type Session } from "./session";

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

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
      row("❯ 1. Yes", "accent"),
      row("  2. No, and tell Claude what to do differently", "dim"),
      `<span class="t-box">╰${"─".repeat(w - 1)}╯</span>`,
    ].join("\n");
  }
  if (a.def.kind === "shell" && a.state === "idle") return `<span class="t-accent">~/condr forward-port-form ❯</span> <span class="cursor"></span>`;
  return "";
};

/** A Pane's screen: the agent's output, then what it shows while it works or waits. */
export const screen = (a: Agent, t: number) => {
  const status = live(a, t);
  // An agent CLI leaves a blank line above its working line too; a shell's prompt follows its output.
  return a.lines.map(line).join("\n") + (status ? `${a.def.kind === "shell" ? "\n" : "\n\n"}${status}` : "");
};

/** The input line at the bottom of an agent's Pane. */
export const footer = (a: Agent) => {
  if (a.def.kind === "claude")
    return `<div class="pane-input"><span class="t-dim">&gt;</span> <span class="cursor"></span></div><div class="pane-hint t-dim">⏵⏵ accept edits on <span class="t-faint">(shift+tab to cycle)</span></div>`;
  if (a.def.kind === "codex") return `<div class="pane-input pane-input-codex"><span class="t-dim">›</span> <span class="t-faint">Ask Codex to do anything</span></div><div class="pane-hint t-dim">~/code/${a.def.workspace} · ${WORKSPACES[a.def.workspace].branch}</div>`;
  if (a.def.kind === "opencode") return `<div class="pane-input"><span class="t-dim">&gt;</span> <span class="cursor"></span></div>`;
  return "";
};

/** The heading of a Pane: its state dot, the agent's mark and name. */
export const paneTitle = (a: Agent) =>
  `${a.def.kind === "shell" ? "" : dot(a.state)}${mark(a.def.kind)}<span>${a.def.kind === "shell" ? "Terminal" : KIND_NAME[a.def.kind]}</span>`;

const needs = (a: Agent) => a.state === "blocked" || a.state === "error";
const title = (a: Agent) => a.def.tasks[a.task].title;

const avatar = (ws: string) => `<i class="avatar" style="--c:${WORKSPACES[ws].color}">${ws[0].toUpperCase()}</i>`;

const agentRow = (a: Agent, t: number) =>
  `<li class="sb-agent${needs(a) ? " is-needs" : ""}" data-key="${a.def.id}">${mark(a.def.kind)}<span class="sb-text"><b>${esc(title(a))}</b>${needs(a) ? `<small>${esc(a.detail)}</small>` : ""}</span>${dot(a.state)}<span class="sb-age">${elapsed(t - a.since)}</span></li>`;

/** A row at the top of the sidebar: its icon, its name and what sits at its end. */
const topRow = (ico: string, name: string, end = "") => `<div class="sb-row"><i class="ico ico-${ico}"></i><span>${name}</span>${end}</div>`;

/** The left sidebar: Search, Tasks, Experts and Forward Ports, Needs you, then each Device's Workspaces and their agents. */
export const sidebar = (s: Session, opts: { focus?: string } = {}) => {
  const agents = s.agents.filter((a) => a.def.kind !== "shell");
  const waiting = agents.filter(needs);
  const parts: string[] = [
    `<div class="sb-top">${topRow("search", "Search", `<kbd class="sb-keys" title="Shift twice">⇧⇧</kbd>`)}${topRow("tasks", "Tasks")}${topRow("experts", "Experts")}${topRow("ports", "Forward Ports")}</div>`,
  ];
  parts.push(
    `<div class="sb-head">Needs you</div><ul class="sb-needs">${
      waiting.length
        ? waiting.map((a) => `<li data-key="n-${a.def.id}">${mark(a.def.kind)}<span class="sb-text"><b>${a.def.workspace} · ${a.def.device}</b><small>${esc(a.detail)}</small></span></li>`).join("")
        : `<li class="sb-empty">Nobody is waiting on you.</li>`
    }</ul>`,
  );
  for (const d of DEVICES) {
    const spaces = Object.entries(WORKSPACES).filter(([, w]) => w.device === d.name);
    parts.push(`<div class="sb-device"><i class="ico ico-server"></i><span>${"local" in d ? "Local" : d.name}</span></div><ul class="sb-spaces">`);
    for (const [ws, w] of spaces) {
      const mine = agents.filter((a) => a.def.workspace === ws);
      const c = (st: AgentState[]) => mine.filter((a) => st.includes(a.state)).length;
      const badges = [
        [c(["blocked", "error"]), "blocked"],
        [c(["working"]), "working"],
        [c(["done"]), "done"],
      ]
        .filter(([n]) => n)
        .map(([n, st]) => `<span class="sb-count">${dot(st as AgentState)}${n}</span>`)
        .join("");
      parts.push(
        `<li class="sb-space${ws === opts.focus ? " is-current" : ""}">${avatar(ws)}<span class="sb-text"><b>${ws}</b><small>${w.branch}</small></span>${badges}</li>`,
        mine.length ? `<ul class="sb-agents">${mine.map((a) => agentRow(a, s.t)).join("")}</ul>` : "",
      );
    }
    parts.push(`</ul>`);
  }
  return parts.join("");
};

