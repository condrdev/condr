// The Tasks view drawn from the simulated Session (ADR 0068): To do, then a column per state,
// and under the board the selected card's agent in its own Pane. Strings, no DOM, so the build
// writes the first frame and home.ts redraws it.
import { DEVICES, KIND_NAME, WORKSPACES, taskOf, type Agent, type AgentState, type Session } from "./session";
import { STATE_LABEL, dot, esc, footer, mark } from "./render";

export interface Todo {
  title: string;
  device: string;
}

export const TODOS: Todo[] = [
  { title: "Add dark mode to the dashboard", device: "build-box" },
  { title: "Upgrade the loader to Arrow", device: "gpu-box" },
];

export const COLUMNS: [id: string, name: string, mark: AgentState][] = [
  ["todo", "To do", "idle"],
  ["needs", "Needs you", "blocked"],
  ["done", "Done", "done"],
  ["working", "Working", "working"],
  ["idle", "Idle", "idle"],
];

const column = (a: Agent) => (a.state === "blocked" || a.state === "error" ? "needs" : a.state);
const deviceName = (d: string) => (d === DEVICES[0].name ? "Local" : d);

const card = (a: Agent, selected: boolean) =>
  `<button type="button" class="tk-card${selected ? " is-selected" : ""}" data-key="${a.def.id}" data-card="${a.def.id}">` +
  `<span class="tk-card-head">${mark(a.def.kind)}<b>${esc(taskOf(a).title)}</b><span class="tk-state tk-${a.state}">${STATE_LABEL[a.state]}</span></span>` +
  `<span class="tk-meta">${a.def.workspace}<i class="tk-tag">${deviceName(a.def.device)}</i></span>` +
  `<span class="tk-meta">${WORKSPACES[a.def.workspace].branch}</span>` +
  (column(a) === "needs" ? `<span class="tk-detail">${esc(a.detail)}</span>` : "") +
  `</button>`;

const todoCard = (t: Todo) =>
  `<div class="tk-card tk-todo" data-key="todo-${esc(t.title)}"><span class="tk-card-head">${dot("idle")}<b>${esc(t.title)}</b></span><span class="tk-meta">${deviceName(t.device)}</span></div>`;

/** Each column's count and cards, for the Devices `device` picks ("all" for every one). */
export const columns = (s: Session, todos: Todo[], device: string, selected: string) => {
  const mine = (d: string) => device === "all" || d === device;
  const agents = s.agents.filter((a) => a.def.kind !== "shell" && mine(a.def.device));
  return COLUMNS.map(([id]) => {
    const cards = id === "todo" ? todos.filter((t) => mine(t.device)).map(todoCard) : agents.filter((a) => column(a) === id).map((a) => card(a, a.def.id === selected));
    return { id, n: cards.length, html: cards.join("") || (id === "todo" ? "" : `<p class="tk-empty">Nothing here</p>`) };
  });
};

/** The heading over the selected agent's Pane: where it runs. */
export const termHead = (a: Agent) =>
  `${mark(a.def.kind)}<b>${esc(taskOf(a).title)}</b><span>${a.def.workspace} · ${WORKSPACES[a.def.workspace].branch} · ${KIND_NAME[a.def.kind]} · ${deviceName(a.def.device)}</span>`;

/** Under an Error, the input suggests trying again, as Claude Code suggests a prompt. */
export const termFoot = (a: Agent) =>
  a.state === "error"
    ? `<div class="pane-input"><span class="t-dim">&gt;</span> <button type="button" class="t-answer t-faint" data-answer="${a.def.id}">Try again ⏎</button></div>`
    : footer(a);
