// The Devices chapter's drawing: a factory floor in isometric line. Each Device's work rides a
// feeder onto the main conveyor and into the MacBook, the one window, and the iPhone hears from
// there who needs you. SVG strings, drawn once at build time; index.css ("Devices") runs the
// belts and lights the screens from the agents' states.
import { PHONE } from "./render";

/** The floor's size, in the pixels the drawing is made in. */
export const FLOOR = { w: 1320, h: 860 };
const HOME = [292, 590] as const; // where the MacBook stands, the floor's origin

// One unit is one pixel at full size; x runs down-right, y down-left, z up.
const C = Math.cos(Math.PI / 6);
const S = 0.5;
const r2 = (v: number) => +v.toFixed(2);
const at = (x: number, y: number, z = 0): [number, number] => [r2((x - y) * C), r2((x + y) * S - z)];
const pt = (x: number, y: number, z = 0) => at(x, y, z).join(" ");

// Flat artwork on a face: `u` runs right along it and `v` down (on a top face, along x and y).
const face = (m: number[], o: [number, number], body: string) => `<g transform="matrix(${[...m.map(r2), ...o].join(" ")})">${body}</g>`;
const onTop = (x: number, y: number, z: number, body: string) => face([C, S, -C, S], at(x, y, z), body);
const onLeft = (x: number, y: number, z: number, body: string) => face([C, S, 0, 1], at(x, y, z), body);
const onRight = (x: number, y: number, z: number, body: string) => face([C, -S, 0, 1], at(x, y, z), body);
const rect = (x: number, y: number, w: number, h: number, rx = 0, cls = "") => `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${rx}"${cls && ` class="${cls}"`}/>`;
const disc = (x: number, y: number, r: number, cls: string) => `<circle cx="${x}" cy="${y}" r="${r}" class="${cls}"/>`;
const lines = (...d: [x: number, y: number, w: number][]) => `<path class="soft" d="${d.map(([x, y, w]) => `M${x} ${y}h${w}`).join("")}"/>`;

/** A rectangle lying at height z, its corners rounded by r. */
const slab = (x0: number, y0: number, x1: number, y1: number, z: number, r: number, cls = "") =>
  `<path${cls && ` class="${cls}"`} d="M${pt(x0 + r, y0, z)}L${pt(x1 - r, y0, z)}Q${pt(x1, y0, z)} ${pt(x1, y0 + r, z)}L${pt(x1, y1 - r, z)}Q${pt(x1, y1, z)} ${pt(x1 - r, y1, z)}L${pt(x0 + r, y1, z)}Q${pt(x0, y1, z)} ${pt(x0, y1 - r, z)}L${pt(x0, y0 + r, z)}Q${pt(x0, y0, z)} ${pt(x0 + r, y0, z)}Z"/>`;

/** A box: its foot, its sides over the foot's back half, then its top. A sharp one shows its near edge. */
const box = (x0: number, y0: number, x1: number, y1: number, z0: number, z1: number, r: number, edge = true) => {
  const k = r / 4; // how far a quadratic corner stays inside the square one
  const [l, m, n] = [[x0 + k, y1 - k], [x1 - k, y0 + k], [x1 - k, y1 - k]] as const;
  return (
    slab(x0, y0, x1, y1, z0, r) +
    `<path class="fill" d="M${pt(...l, z0)}L${pt(...m, z0)}L${pt(...m, z1)}L${pt(...l, z1)}Z"/>` +
    `<path d="M${pt(...l, z0)}L${pt(...l, z1)}M${pt(...m, z0)}L${pt(...m, z1)}${edge ? `M${pt(...n, z0)}L${pt(...n, z1)}` : ""}"/>` +
    slab(x0, y0, x1, y1, z1, r)
  );
};

/** A server cabinet, its door a column of blades. */
const cabinet = () =>
  box(-56, -58, 56, 58, 0, 150, 6) +
  onLeft(-56, 58, 150, rect(9, 10, 94, 130, 4) + [0, 1, 2, 3, 4, 5, 6].map((i) => {
    const y = 16 + i * 17.5;
    return rect(14, y, 84, 13, 2, "soft") + disc(21, y + 6.5, 1.8, "led") + disc(27, y + 6.5, 1.8, "led led-2") + `<path class="soft" d="M${36 + (i % 3) * 8} ${y + 6.5}H92"/>`;
  }).join("")) +
  onRight(56, 58, 150, [0, 1, 2, 3, 4, 5, 6, 7].map((i) => lines([30, 26 + i * 6, 56])).join(""));

const mini = () =>
  box(-56, -56, 56, 56, 0, 36, 28, false) +
  onLeft(-56, 56, 36, rect(34, 12, 4, 12, 2, "soft") + rect(44, 12, 4, 12, 2, "soft") + disc(80, 19, 2, "led"));

/** A tower with its side off: two fans that turn while an agent here works. */
const tower = () => {
  const blade = (x: number, i: number) => {
    const p = (r: number, a: number) => `${r2(x + r * Math.cos(a))} ${r2(70 + r * Math.sin(a))}`;
    const a = (i * Math.PI) / 3;
    return `M${p(5, a)}Q${p(13, a)} ${p(17, a + 0.6)}`;
  };
  const fan = (x: number) => disc(x, 70, 20, "soft") + `<g class="fan" style="transform-origin:${x}px 70px"><path class="soft" d="${[0, 1, 2, 3, 4, 5].map((i) => blade(x, i)).join("")}"/></g>` + disc(x, 70, 4, "soft");
  return (
    box(-36, -66, 36, 66, 0, 146, 6) +
    onLeft(-36, 66, 146, disc(13, 14, 2, "led") + lines(...[...Array(10)].map((_, i): [number, number, number] => [12, 32 + i * 10.5, 48]))) +
    onRight(36, 66, 146, rect(10, 12, 112, 122, 5, "soft") + rect(16, 42, 100, 56, 4) + fan(41) + fan(91) + lines([22, 26, 60], [22, 114, 88]))
  );
};

/** The MacBook, its screen the one window: a light and a row per Device, then the Panes. */
const laptop = () => {
  const [w, h, tilt] = [212, 140, 0.24];
  const [sin, cos] = [Math.sin(tilt), Math.cos(tilt)];
  const lid = (back: number, body: string) => face([C, S, -C * sin, S * sin + cos], at(-w / 2, -72 - h * sin - back, 8 + h * cos), body);
  const row = (id: string, y: number) => disc(17, y, 2.8, `pilot pilot-${id}`) + lines([25, y, 26]);
  return (
    box(-w / 2, -76, w / 2, 76, 0, 8, 12) +
    onTop(-w / 2, -76, 8, [0, 1, 2, 3].map((i) => `<path class="keys" d="M20 ${24 + i * 15}H${w - 20}"/>`).join("") + rect(72, 92, 68, 44, 5, "soft")) +
    lid(5, rect(0, 0, w, h, 9)) +
    lid(0, rect(0, 0, w, h, 9) + rect(7, 7, w - 14, h - 14, 4, "screen") + `<path class="soft" d="M58 7V${h - 7}"/>` + row("build-box", 24) + row("gpu-box", 42) + row("macmini", 60) + row("MacBook", 78) + rect(64, 13, 76, h - 26, 3, "focused") + rect(145, 13, 54, 54, 3, "soft") + rect(145, 72, 54, h - 85, 3, "soft") + lines([71, 25, 44], [71, 35, 56], [71, 45, 36], [71, 61, 50], [71, 71, 60], [71, 81, 28], [152, 25, 30], [152, 35, 40], [152, 45, 22], [152, 84, 38], [152, 94, 26]) + `<path class="caret" d="M71 112h6"/>`)
  );
};

/** The iPhone, facing the other way and plugged into nothing. */
const phone = () => {
  const [w, h] = [62, 124];
  const body = (x: number, art: string) => onRight(x, w / 2, h, art);
  const [ax, ay] = at(4, 0, h);
  return (
    body(-6, rect(0, 0, w, h, 11)) +
    body(3, rect(0, 0, w, h, 11) + rect(4, 4, w - 8, h - 8, 8, "screen") + rect(23, 9, 16, 4, 2, "soft") + rect(10, 24, 42, 26, 4, "call") + lines([10, 62, 26], [10, 71, 36], [10, 86, 30], [10, 95, 40]) + `<path class="soft" d="M23 113h16"/>`) +
    [0, 1, 2].map((i) => `<path class="wave wave-${i}" d="M${r2(ax - 7 - i * 6)} ${r2(ay - 16 - i * 6)}a${10 + i * 8} ${10 + i * 8} 0 0 1 ${14 + i * 12} 0"/>`).join("")
  );
};

/** Every machine: where it stands on the floor, its pad's half sizes, its drawing and the box around it. */
const MACHINES: Record<string, { x: number; y: number; pad: [number, number]; art: string; box: [x: number, y: number, w: number, h: number] }> = {
  "build-box": { x: 0, y: -742, pad: [88, 90], art: cabinet(), box: [-104, -212, 208, 272] },
  macmini: { x: 380, y: -545, pad: [84, 84], art: mini(), box: [-104, -96, 208, 156] },
  "gpu-box": { x: 352, y: -236, pad: [68, 96], art: tower(), box: [-94, -212, 188, 268] },
  MacBook: { x: 0, y: 0, pad: [130, 104], art: laptop(), box: [-162, -192, 324, 288] },
  [PHONE]: { x: 306, y: 38, pad: [48, 54], art: phone(), box: [-56, -166, 112, 190] },
};
export const STATIONS = Object.fromEntries(
  Object.entries(MACHINES).map(([name, { x, y, art, box: b }]) => {
    const [dx, dy] = at(x, y);
    return [name, { x: HOME[0] + dx, y: HOME[1] + dy, art, box: b }];
  }),
);

const WIDE = 15; // half a belt's width
const TOP = 18; // how high it carries
/** A conveyor from one end to the other along x or y: legs, bed, and rollers that turn towards the far end. */
const conveyor = (x0: number, y0: number, x1: number, y1: number) => {
  const alongY = x0 === x1;
  const [a, b] = alongY ? [Math.min(y0, y1), Math.max(y0, y1)] : [Math.min(x0, x1), Math.max(x0, x1)];
  const legs = Array.from({ length: Math.floor((b - a) / 78) + 1 }, (_, i) => a + 14 + i * 78)
    .map((p) => (alongY ? `M${pt(x0 + WIDE, p, 10)}L${pt(x0 + WIDE, p)}` : `M${pt(p, y0 + WIDE, 10)}L${pt(p, y0 + WIDE)}`))
    .join("");
  const bed = alongY ? box(x0 - WIDE, a, x0 + WIDE, b, 10, TOP, 3) : box(a, y0 - WIDE, b, y0 + WIDE, 10, TOP, 3);
  return `<path d="${legs}"/>${bed}${onTop(0, 0, TOP, `<path class="rollers" d="M${x0} ${y0}L${x1} ${y1}"/>`)}`;
};

// What rides the belts, drawn around the point it rides on. Every route delivers one each BEAT
// seconds; the last number is its head start, chosen so crates never meet where belts join.
const BEAT = 6;
const crate = box(-8, -8, 8, 8, 0, 15, 2);
const route = (beats: number, phase: number, ...corners: [number, number][]) => {
  const d = corners.map(([x, y], i) => `${i ? "L" : "M"}${pt(x, y, TOP)}`).join("");
  return `<g class="route">${Array.from({ length: beats }, (_, i) => `<g class="crate" style="offset-path:path('${d}');--at:${r2(((i + 0.5) / beats) * 100)}%;animation-duration:${beats * BEAT}s;animation-delay:${-(i * BEAT + phase)}s">${crate}</g>`).join("")}</g>`;
};

/** The floor under the machines: their pads, the conveyors and the crates. */
export const ground = () => {
  const [cab, mac, gpu, home] = [MACHINES["build-box"], MACHINES.macmini, MACHINES["gpu-box"], MACHINES.MacBook];
  const [from, to] = [cab.y + 58, home.y - 86];
  return `<g transform="translate(${HOME.join(" ")})">${
    Object.entries(MACHINES).map(([name, { x, y, pad: [w, h] }]) => slab(x - w, y - h, x + w, y + h, 0, 18, `station station-${name}`)).join("") +
    conveyor(0, from, 0, to) +
    conveyor(mac.x - 50, mac.y, WIDE, mac.y) +
    conveyor(gpu.x - 36, gpu.y, WIDE, gpu.y) +
    route(3, 0, [mac.x - 60, mac.y], [0, mac.y], [0, to]) +
    route(2, 5, [0, from], [0, to]) +
    route(2, 1.5, [gpu.x - 46, gpu.y], [0, gpu.y], [0, to])
  }</g>`;
};
