---
version: 1
slug: "src-pages-index-astro"
primary_target: "src/pages/[...locale]/index.astro"
related_targets: ["src/layouts/Site.astro","src/styles/home.css"]
---

# Homepage (condr.dev /)

Scope: the marketing home page, `src/pages/[...locale]/index.astro`, in four languages (`src/i18n/`), with the shared shell in `src/layouts/Site.astro` and `src/styles/home.css` (the download page inherits the shell). Visitor mode: Persuade.

Audience: developers running several CLI coding agents, some on remote machines. Job: decide whether Condr is worth installing. Action: download the desktop app for their platform, or copy the headless install command. Proof: the product doing its job on the page itself (a live simulated Session), the real offscreen screenshots in `assets/screenshots/`, the real agent marks, real CLI commands from the automation docs. No testimonials, counts or benchmarks exist; none may be invented. The simulated Session is labelled as a demo.

Owner direction (2026-11-28): rebuild boldly; the three references (t3code, superset, herdr) set the feature-first bar, not the look. Delegated every decision.

## Direction contract

THESIS: The page is a terminal that never hangs up. Every chapter is set on one character-cell grid in Condr's own terminal theme, and the product runs live on it instead of sitting in a screenshot frame. Refuses the category page: centred headline, glowing product shot, row of icon cards, logo strip.

OWN-WORLD: Ground is the app's own night (#05070a page, #090c10 / #0d1117 surfaces), ink #e6edf3, dim #8b949e, hairlines #30363d. State colours do the only colour work: amber #d29922 Working, red #ff7b72 Blocked/Needs you (the hottest colour, reserved for what needs a person), green #3fb950 Done, blue #58a6ff focus and links. Doto dot-matrix display headlines; Martian Mono for everything the page prints; the recreated app keeps its own system sans and terminal monospace. Box-drawn panes with titles set into the frame, inverse-video controls, a block cursor, a persistent tmux-style status line. The close is the one chapter set in inverse video, ink ground and night type, the way a terminal shows the selected line: the page ends on what to choose.

STORY: Five blocks, product first, one sentence each. The showcase under the headline holds every view of the app behind a row of Tabs (Agents live, Panes, Tasks, Git Graph, Diff beside the agent), advancing on their own until someone picks one; then remote Devices, the Companion, agents running agents, and install. No technical explanation on the page; that is the docs' job.

FIRST VIEWPORT: Full-width live Condr window, its real chrome (sidebar with Needs you and Devices, tabs, three panes streaming Claude Code, Codex and a test run). Above it, on the page's axis (owner, 2026-12-25: visitors look at the middle first), the Doto headline "The workspace for coding agents." at display scale, the lede, a large inverse-video Download for <platform>, and the copyable install command as one small line under it. A small line over its right corner says it is a simulated Session running in the page. The status line sits fixed at the viewport bottom from the first frame.

FORM: The terminal itself, candidate 7 of 7 (signal-box mimic panel, split-flap board, telephone exchange, conductor's score, on-air studio, engineering blueprint, terminal). seed:efe0ab4f738805f7
Raised by the fusion-cutting bench: the place you stopped is persisted and re-flagged on return; the page remembers the visitor's last visit and fast-forwards the Session by the real time away. State is a mark, not only a hue: every state carries its glyph.
Raised by the Polish poster: one hot colour, red, spent only on what needs a person.
Raised by the arcade marquee row: every demo runs as an attract loop while idle and lights only the active pane; idle panes dim.
Raised by the accretion disk: one fixed point the whole page returns to, the Server's status line, never leaves the viewport.
Raised by the ink basin: controls carry Condr's real verbs (Split Right, Close Window, Reconnect), and the demo answers them truthfully.

FINISH: unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance

## Signature interaction

The live window: Condr itself, running in the first viewport, agents streaming and changing state, and a returning visitor's Session fast-forwarded by the real time away. Motion grammar: cells, not curves. Things arrive by resolving out of the dot matrix (headlines light dot by dot, screenshots resolve through it), panes split along cell lines, and state changes slide rows; ease-out-expo, nothing bounces.

Owner feedback, 2026-11-28, second round: the page was too long; it is five blocks now, with everything but remote, mobile and orchestration moved into the showcase's Tabs, as herdr's home page switches views.

Owner feedback, 2026-11-28: a scroll-driven hang-up story was cut, since scrolling to trigger it was not intuitive and persistence is common to the category; the newest features (Tasks, Git Graph, the Diff beside the agent) lead instead, shown as real screenshots, and technical and explanatory copy was cut to one sentence per chapter.

Owner direction, 2026-12-25: remote Devices are drawn as an isometric line-art software factory with the phone in it; a dot-matrix production line was tried and rejected. No status lamps on the machines and no dock under the phone.

## Unresolved

- crates/condr-gui/src/app/screenshots/website.rs still renders needs-you.png and panes.png, which the home page no longer uses.
