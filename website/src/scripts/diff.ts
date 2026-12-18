// The Diff view: the change the simulated Claude Code and Codex made on forward-port-form, one
// file at a time, unified or split, with folds of unchanged lines that open on a click.
import { esc } from "./render";

/** A line with its mark (" ", "-" or "+"), lines left out with no text, or a fold that opens. */
type Entry = string | { skip: number } | { fold: string[] };

interface DiffFile {
  path: string;
  /** The first line number, in both the old and the new file. */
  start: number;
  entries: Entry[];
}

export const FILES: DiffFile[] = [
  {
    path: "crates/condr-gui/src/app/ports.rs",
    start: 1,
    entries: [
      { skip: 120 },
      " impl PortsPage {",
      "     pub(super) fn open_forward_dialog(",
      "         &mut self,",
      "         scope: PortsScope,",
      "         window: &mut Window,",
      "         cx: &mut Context<Self>,",
      "     ) {",
      "-        // A form to add a forward comes later.",
      "-        let _ = (scope, window);",
      "+        if self.ports_form.is_none() {",
      "+            self.ports_form = Some(self.forward_form(scope, window, cx));",
      "+        }",
      "+        cx.notify();",
      "     }",
      " ",
      "+    fn forward_form(&mut self, scope: PortsScope, window: &mut Window, cx: &mut Context<Self>) -> Form {",
      "+        let port = cx.new(|cx| InputState::new(window, cx).placeholder(\"5173\"));",
      "+        let local = cx.new(|cx| InputState::new(window, cx).placeholder(\"Same as remote\"));",
      "+        for input in [&port, &local] {",
      "+            cx.subscribe(input, |this, _, event: &InputEvent, cx| {",
      "+                if matches!(event, InputEvent::Change) {",
      "+                    this.form_error = None;",
      "+                }",
      "+            })",
      "+            .detach();",
      "+        }",
      "+        Form { scope, port, local, pending: false }",
      "+    }",
      " ",
      {
        fold: [
          "    fn close_form(&mut self, cx: &mut Context<Self>) {",
          "        self.ports_form = None;",
          "        self.form_error = None;",
          "        cx.notify();",
          "    }",
          "",
        ],
      },
      "     pub(super) fn submit_forward(",
      "         &mut self,",
      "-        scope: PortsScope,",
      "+        key: ConnectionKey,",
      "         window: &mut Window,",
      "         cx: &mut Context<Self>,",
      "     ) {",
      { fold: ["        let Some(form) = self.ports_form.as_mut() else {", "            return;", "        };"] },
      "-        let key = match scope {",
      "-            PortsScope::Device(key) => Some(key),",
      "-            PortsScope::All => form.device,",
      "-        };",
      "         let port_text = form.port.read(cx).value().trim().to_owned();",
      "         let local_text = form.local.read(cx).value().trim().to_owned();",
      "+        let parse = |text: &str| text.parse::<u16>().ok().filter(|port| *port != 0);",
      { skip: 211 },
    ],
  },
  {
    path: "crates/condr-gui/src/app/gui_state.rs",
    start: 1,
    entries: [
      { skip: 83 },
      " #[derive(Clone, Debug, Default, PartialEq)]",
      " pub struct WindowState {",
      "     pub sidebar_width: f32,",
      "     pub right_sidebar: RightSidebarState,",
      "+    /// The ports each Device forwards, so they come back after a restart.",
      "+    pub forwards: Vec<Forward>,",
      "-    pub ports_open: bool,",
      "+    pub ports: PortsState,",
      " }",
      " ",
      "+#[derive(Clone, Debug, PartialEq)]",
      "+pub struct Forward {",
      "+    pub device: ServerId,",
      "+    pub remote: u16,",
      "+    pub local: u16,",
      "+}",
      "+",
      { fold: ["impl WindowState {", "    pub fn new() -> Self {", "        Self::default()", "    }", "}"] },
      { skip: 160 },
    ],
  },
  {
    path: "crates/condr-gui/src/app/tests/ports.rs",
    start: 1,
    entries: [
      "+use super::*;",
      "+",
      "+#[gpui::test]",
      "+fn rejects_a_taken_port(cx: &mut TestAppContext) {",
      "+    let (page, cx) = ports_page(cx);",
      "+    let taken = std::net::TcpListener::bind(\"127.0.0.1:0\").unwrap();",
      "+    let port = taken.local_addr().unwrap().port();",
      "+    fill(&page, \"5173\", &port.to_string(), cx);",
      "+    submit(&page, cx);",
      "+    assert_eq!(page.read_with(cx, |page, _| page.form_error()), Some(\"Port in use\"));",
      "+}",
      "+",
      "+#[gpui::test]",
      "+fn rejects_local_port_zero(cx: &mut TestAppContext) {",
      "+    let (page, cx) = ports_page(cx);",
      "+    fill(&page, \"5173\", \"0\", cx);",
      "+    submit(&page, cx);",
      "+    assert!(page.read_with(cx, |page, _| page.ports_form.is_some()));",
      "+}",
    ],
  },
];

const lines = (f: DiffFile) => f.entries.filter((e): e is string => typeof e === "string");
export const stat = (f: DiffFile) => [lines(f).filter((l) => l[0] === "+").length, lines(f).filter((l) => l[0] === "-").length];

// Enough of Rust, TypeScript, Python and TOML to read: comments, strings, keywords, types, calls
// and macros, numbers.
const CODE = /((?:\/\/|#(?![[!])).*$)|("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*')|\b(fn|let|mut|pub|if|else|for|in|match|return|self|Self|super|use|impl|struct|const|true|false|Some|None|move|export|function|async|await|import|from|def|yield|of|eval|alias)\b|\b([A-Z]\w*)\b|\b(\w+)(?=\s*[(!])|\b(\d+)\b/g;
const TOKEN = ["c", "s", "k", "t", "f", "n"];
export const highlight = (code: string) => {
  let out = "";
  let last = 0;
  for (const m of code.matchAll(CODE)) {
    out += esc(code.slice(last, m.index)) + `<span class="hl-${TOKEN[m.slice(1).findIndex(Boolean)]}">${esc(m[0])}</span>`;
    last = m.index! + m[0].length;
  }
  return out + esc(code.slice(last));
};

/** One file's diff as table rows: unified, or split with removed lines beside added ones. */
export const diff = (f: DiffFile, split: boolean, open: Set<number>) => {
  let o = f.start;
  let n = f.start;
  const out: string[] = [];
  const context = (code: string) => {
    const c = highlight(code);
    out.push(split ? `<tr><td>${o}</td><td>${c}</td><td>${n}</td><td>${c}</td></tr>` : `<tr><td>${o}</td><td>${n}</td><td>${c}</td></tr>`);
    o++, n++;
  };
  let dels: string[] = [];
  let adds: string[] = [];
  const flush = () => {
    if (split)
      for (let i = 0; i < Math.max(dels.length, adds.length); i++) {
        const d = i < dels.length ? `<td class="df-del">${o + i}</td><td class="df-del">${highlight(dels[i])}</td>` : `<td class="df-none"></td><td class="df-none"></td>`;
        const a = i < adds.length ? `<td class="df-add">${n + i}</td><td class="df-add">${highlight(adds[i])}</td>` : `<td class="df-none"></td><td class="df-none"></td>`;
        out.push(`<tr>${d}${a}</tr>`);
      }
    else {
      dels.forEach((d, i) => out.push(`<tr class="df-del"><td>${o + i}</td><td></td><td>${highlight(d)}</td></tr>`));
      adds.forEach((a, i) => out.push(`<tr class="df-add"><td></td><td>${n + i}</td><td>${highlight(a)}</td></tr>`));
    }
    o += dels.length;
    n += adds.length;
    dels = [];
    adds = [];
  };
  f.entries.forEach((e, i) => {
    if (typeof e === "string" && e[0] === "-") return void dels.push(e.slice(1));
    if (typeof e === "string" && e[0] === "+") return void adds.push(e.slice(1));
    flush();
    if (typeof e === "string") return context(e.slice(1));
    const count = "skip" in e ? e.skip : e.fold.length;
    if ("fold" in e && open.has(i)) return e.fold.forEach(context);
    const label = `${count} unchanged ${count === 1 ? "line" : "lines"}`;
    out.push(`<tr class="df-gap"><td colspan="${split ? 4 : 3}">${"fold" in e ? `<button type="button" data-fold="${i}"><i class="ico ico-chevron"></i>${label}</button>` : `<span>⋯ ${label}</span>`}</td></tr>`);
    o += count;
    n += count;
  });
  flush();
  const cols = split ? `<col class="df-n"><col><col class="df-n"><col>` : `<col class="df-n"><col class="df-n"><col>`;
  return `<colgroup>${cols}</colgroup><tbody>${out.join("")}</tbody>`;
};

/** The Changes list: every changed file, the open one marked. */
export const changes = (selected: number) =>
  FILES.map((f, i) => {
    const [add, del] = stat(f);
    const cut = f.path.lastIndexOf("/");
    return `<li><button type="button" class="df-file${i === selected ? " is-current" : ""}" data-go="diff:${i}"><i class="gg-st gg-st-${del ? "M" : "A"}"></i><span class="sb-text"><b>${f.path.slice(cut + 1)}</b><small>${f.path.slice(0, cut)}</small></span><span class="df-stat"><ins>+${add}</ins>${del ? `<del>−${del}</del>` : ""}</span></button></li>`;
  }).join("");

/** The Diff Pane's heading: the file, what it is against, its counts. */
export const diffHead = (f: DiffFile) => {
  const [add, del] = stat(f);
  return `<b>${f.path}</b><span class="df-against">Against HEAD</span><span class="df-stat"><ins>+${add}</ins>${del ? `<del>−${del}</del>` : ""}</span>`;
};

/** A changed file as it is now, for Preview: its kept and added lines, the lines left out as gaps. */
export const newSide = (path: string) => {
  const f = FILES.find((f) => f.path === path)!;
  const out: (string | number)[] = [];
  for (const e of f.entries) {
    if (typeof e !== "string") "skip" in e ? out.push(e.skip) : out.push(...e.fold);
    else if (e[0] !== "-") out.push(e.slice(1));
  }
  return { start: f.start, lines: out };
};
