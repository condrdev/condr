// Git Graph (ADR 0079) on the sample repository the offscreen screenshots build
// (crates/condr-gui/src/app/screenshots/website.rs, dashboard_history): its commits, the lanes
// they draw, filtering by branch, author or text, and the selected commit's details.
import { esc } from "./render";

interface Commit {
  hash: string;
  subject: string;
  author: string;
  date: string;
  parents: string[];
  /** The branch whose colour its lane takes. */
  on: string;
  /** Added or Modified, and the path. */
  files: [status: "A" | "M", path: string][];
  refs: string[];
}

const C = (hash: string, subject: string, author: string, date: string, parents: string, on: string, files: string, refs: string[] = []): Commit => ({
  hash,
  subject,
  author,
  date,
  parents: parents ? parents.split(" ") : [],
  on,
  files: files.split(", ").map((f) => [f[0] as "A" | "M", f.slice(2)]),
  refs,
});

// Newest first, as the Server walks them.
export const COMMITS: Commit[] = [
  C("b094a418", "Orders: remember the page size", "Sam Rivera", "2026/11/18 10:50", "02cc798b", "main", "M src/pages/Orders.tsx", ["main"]),
  C("b137997c", "Statistics: cache the totals for an hour", "Mia Chen", "2026/11/18 09:20", "bd2265ce", "feat/statistics", "M src/api/totals.ts", ["feat/statistics"]),
  C("bd2265ce", "Statistics: chart with a range picker", "Mia Chen", "2026/11/18 07:50", "ef9e4ab2", "feat/statistics", "A src/pages/Statistics.tsx", ["origin/feat/statistics"]),
  C("02cc798b", "Release 1.4", "Mia Chen", "2026/11/18 06:20", "56921907", "main", "A CHANGELOG.md", ["origin/main", "v1.4"]),
  C("56921907", "Merge branch 'fix/date-range'", "Jo Park", "2026/11/18 04:50", "86aaf317 ee83653b", "main", "A src/components/RangePicker.tsx"),
  C("ee83653b", "Fix the range picker's time zone", "Jo Park", "2026/11/18 03:20", "86aaf317", "fix/date-range", "A src/components/RangePicker.tsx", ["fix/date-range"]),
  C("86aaf317", "Merge branch 'feat/csv-export'", "Sam Rivera", "2026/11/18 01:50", "af383ce3 07e3f305", "main", "A src/lib/export.ts, M src/pages/Orders.tsx"),
  C("ef9e4ab2", "Statistics: weekly totals query", "Mia Chen", "2026/11/18 00:20", "af383ce3", "feat/statistics", "A src/api/totals.ts"),
  C("af383ce3", "Upgrade to React 19", "Jo Park", "2026/11/17 22:50", "2250aa7b", "main", "A package.json"),
  C("07e3f305", "Export: a button on the orders table", "Sam Rivera", "2026/11/17 21:20", "8a458a73", "feat/csv-export", "M src/pages/Orders.tsx", ["feat/csv-export"]),
  C("8a458a73", "Export: stream the orders as CSV", "Sam Rivera", "2026/11/17 19:50", "2250aa7b", "feat/csv-export", "A src/lib/export.ts"),
  C("2250aa7b", "Orders table with paging", "Mia Chen", "2026/11/17 18:20", "8a749b64", "main", "A src/pages/Orders.tsx"),
  C("8a749b64", "Scaffold the dashboard with Vite", "Mia Chen", "2026/11/17 16:50", "", "main", "A README.md"),
];

const COLOR: Record<string, string> = { main: "#d29922", "feat/statistics": "#58a6ff", "fix/date-range": "#3fb950", "feat/csv-export": "#bc8cff" };
const byHash = new Map(COMMITS.map((c) => [c.hash, c]));
const colorOf = (hash: string) => COLOR[byHash.get(hash)!.on];

export const REFS = {
  Local: ["main", "feat/csv-export", "feat/statistics", "fix/date-range"],
  Remote: ["origin/main", "origin/feat/statistics"],
  Tags: ["v1.4"],
};
export const AUTHORS = [...new Set(COMMITS.map((c) => c.author))].sort();

/** Every commit `ref` reaches through its parents. */
const reach = (ref: string) => {
  const seen = new Set<string>();
  const walk = (h: string) => {
    if (seen.has(h)) return;
    seen.add(h);
    byHash.get(h)!.parents.forEach(walk);
  };
  walk(COMMITS.find((c) => c.refs.includes(ref))!.hash);
  return seen;
};
const REACH = new Map(Object.values(REFS).flat().map((r) => [r, reach(r)]));

export interface Filter {
  ref: string;
  author: string;
  text: string;
}

export const visible = (f: Filter) => {
  const text = f.text.trim().toLowerCase();
  return COMMITS.filter(
    (c) =>
      (!f.ref || REACH.get(f.ref)!.has(c.hash)) &&
      (!f.author || c.author === f.author) &&
      (!text || c.subject.toLowerCase().includes(text) || c.hash.startsWith(text)),
  );
};

type Edge = [from: number, to: number, color: string];
interface Row {
  col: number;
  up: Edge[];
  down: Edge[];
  width: number;
}

/**
 * Which lane each commit's dot sits in and the edges each row draws, from the top edge to the
 * middle and from the middle to the bottom edge, as the app's lanes.rs lays them out. A
 * parent the filter hid is left out, so no lane waits for it.
 */
export const layout = (commits: Commit[]): Row[] => {
  const shown = new Set(commits.map((c) => c.hash));
  let lanes: ({ hash: string; color: string } | null)[] = [];
  const free = () => {
    const i = lanes.indexOf(null);
    return i < 0 ? lanes.push(null) - 1 : i;
  };
  return commits.map((c) => {
    let col = lanes.findIndex((l) => l?.hash === c.hash);
    if (col < 0) col = free();
    const up: Edge[] = lanes.flatMap((l, j) => (l ? [[j, l.hash === c.hash ? col : j, l.color] as Edge] : []));
    lanes = lanes.map((l) => (l?.hash === c.hash ? null : l));
    // Lanes this commit opens for its parents, and lanes already waiting for one that it joins.
    const born = new Set<number>();
    const joins: number[] = [];
    c.parents
      .filter((p) => shown.has(p))
      .forEach((p, i) => {
        const at = lanes.findIndex((l) => l?.hash === p);
        if (at >= 0) return void joins.push(at);
        const j = i === 0 ? col : free();
        lanes[j] = { hash: p, color: i === 0 ? COLOR[c.on] : colorOf(p) };
        born.add(j);
      });
    const down: Edge[] = [
      ...lanes.flatMap((l, j) => (l ? [[born.has(j) ? col : j, j, l.color] as Edge] : [])),
      ...joins.map((j): Edge => [col, j, COLOR[c.on]]),
    ];
    while (lanes.length && !lanes[lanes.length - 1]) lanes.pop();
    const width = Math.max(col + 1, ...up.map((e) => e[0] + 1), ...down.map((e) => e[1] + 1));
    return { col, up, down, width };
  });
};

// One lane is 12 units wide and a row 24 tall; CSS sizes the SVG to the row.
const x = (lane: number) => 6 + 12 * lane;
const lanesSvg = (r: Row, color: string) =>
  `<svg class="gg-lanes" viewBox="0 0 ${r.width * 12} 24" style="--n:${r.width}" aria-hidden="true">${[
    ...r.up.map(([a, b, c]) => `<path d="M${x(a)} 0L${x(b)} 12" stroke="${c}"/>`),
    ...r.down.map(([a, b, c]) => `<path d="M${x(a)} 12L${x(b)} 24" stroke="${c}"/>`),
  ].join("")}<circle cx="${x(r.col)}" cy="12" r="3.4" fill="${color}"/></svg>`;

const refLabel = (ref: string, color: string) => `<span class="gg-ref" style="color:${color}"><i class="ico ${ref.startsWith("v") ? "ico-tag" : "ico-branch"}"></i>${ref}</span>`;

/** The table's rows for what the filter keeps. */
export const rows = (f: Filter, selected: string) => {
  const commits = visible(f);
  if (!commits.length) return `<tr><td colspan="4" class="gg-none">No commits match</td></tr>`;
  const lay = layout(commits);
  return commits
    .map((c, i) => {
      const color = COLOR[c.on];
      const merge = c.parents.length > 1;
      return `<tr class="gg-row${c.hash === selected ? " is-selected" : ""}${merge ? " is-merge" : ""}" data-hash="${c.hash}"><td><span class="gg-cell">${lanesSvg(lay[i], color)}<span class="gg-text">${esc(c.subject)}</span>${c.refs.map((r) => refLabel(r, color)).join("")}</span></td><td>${c.author}</td><td>${c.date}</td><td class="gg-hash">${c.hash}</td></tr>`;
    })
    .join("");
};

/** The selected commit: its changed files, then its message and the branches it is in. */
export const details = (hash: string) => {
  const c = byHash.get(hash)!;
  const [day, time] = c.date.split(" ");
  const branches = [...REACH].filter(([r, set]) => !REFS.Tags.includes(r) && set.has(hash)).map(([r]) => r).sort();
  const files = c.files
    .map(([st, path]) => {
      const cut = path.lastIndexOf("/");
      return `<li><i class="gg-st gg-st-${st}" title="${st === "A" ? "Added" : "Modified"}"></i><b>${path.slice(cut + 1)}</b><small>${path.slice(0, cut)}</small><span><ins>+1</ins>${st === "M" ? "<del>−1</del>" : ""}</span></li>`;
    })
    .join("");
  return `<div class="gg-files"><header>Changed files (${c.files.length})</header><ul>${files}</ul></div><div class="gg-message"><b>${esc(c.subject)}</b><p>${c.hash.slice(0, 7)} ${c.author} &lt;${c.author.split(" ")[0].toLowerCase()}@example.com&gt; on ${day} at ${time}</p><p>In ${branches.length} ${branches.length === 1 ? "branch" : "branches"}: ${branches.join(", ")}</p></div>`;
};
