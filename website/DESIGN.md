---
name: Condr
description: The workspace for coding agents. The home and download pages, set in Condr's own terminal theme.
colors:
  night: "#05070a"
  surface: "#090c10"
  raised: "#0d1117"
  hover: "#161b22"
  line: "#30363d"
  line-soft: "rgba(240, 246, 252, .1)"
  ink: "#e6edf3"
  dim: "#8b949e"
  faint: "#7d8590"
  focus-blue: "#58a6ff"
  working-amber: "#d29922"
  needs-red: "#ff7b72"
  done-green: "#3fb950"
  claude-clay: "#d97757"
typography:
  display:
    fontFamily: "Doto, Dots <locale>, ui-monospace, monospace"
    fontSize: "clamp(3rem, 7.4vw, 7rem)"
    fontWeight: 900
    lineHeight: 0.92
    letterSpacing: "-0.01em"
    fontVariation: "\"ROND\" 100"
  headline:
    fontFamily: "Doto, ui-monospace, monospace"
    fontSize: "clamp(2.4rem, 4.6vw, 4.5rem)"
    fontWeight: 900
    lineHeight: 0.98
    letterSpacing: "-0.01em"
    fontVariation: "\"ROND\" 100"
  title:
    fontFamily: "Doto, ui-monospace, monospace"
    fontSize: "26px"
    fontWeight: 800
    lineHeight: 1
    fontVariation: "\"ROND\" 100"
  lede:
    fontFamily: "Martian Mono, ui-monospace, SF Mono, Menlo, Consolas, monospace"
    fontSize: "17px"
    fontWeight: 400
    lineHeight: 1.6
    fontVariation: "\"wdth\" 87.5"
  body:
    fontFamily: "Martian Mono, ui-monospace, SF Mono, Menlo, Consolas, monospace"
    fontSize: "15px"
    fontWeight: 400
    lineHeight: 1.7
    fontVariation: "\"wdth\" 87.5"
  body-secondary:
    fontFamily: "Martian Mono, ui-monospace, SF Mono, Menlo, Consolas, monospace"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.7
  label:
    fontFamily: "Martian Mono, ui-monospace, SF Mono, Menlo, Consolas, monospace"
    fontSize: "12px"
    fontWeight: 400
    lineHeight: 1.4
  key:
    fontFamily: "Martian Mono, ui-monospace, SF Mono, Menlo, Consolas, monospace"
    fontSize: "13px"
    fontWeight: 600
    lineHeight: 1
  app-ui:
    fontFamily: "-apple-system, BlinkMacSystemFont, Segoe UI, system-ui, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    lineHeight: 1.4
  app-terminal:
    fontFamily: "ui-monospace, SF Mono, JetBrains Mono, Menlo, Consolas, monospace"
    fontSize: "12.5px"
    fontWeight: 400
    lineHeight: 1.5
rounded:
  hairline: "3px"
  key: "4px"
  frame: "8px"
  shot: "10px"
  window: "12px"
spacing:
  gap: "24px"
  status: "32px"
  shell-inset: "32px"
  chapter: "168px"
  chapter-mobile: "112px"
  chapter-head: "56px"
components:
  key-primary:
    backgroundColor: "{colors.ink}"
    textColor: "{colors.night}"
    typography: "{typography.key}"
    rounded: "{rounded.key}"
    padding: "0 18px"
    height: "44px"
  key-primary-hover:
    backgroundColor: "{colors.focus-blue}"
    textColor: "{colors.night}"
  key:
    backgroundColor: "transparent"
    textColor: "{colors.ink}"
    typography: "{typography.key}"
    rounded: "{rounded.key}"
    padding: "0 18px"
    height: "44px"
  key-dark:
    backgroundColor: "{colors.night}"
    textColor: "{colors.ink}"
    rounded: "{rounded.key}"
    padding: "0 18px"
    height: "88px"
  key-dark-hover:
    backgroundColor: "{colors.focus-blue}"
    textColor: "{colors.night}"
  command:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.ink}"
    rounded: "{rounded.key}"
    padding: "0 4px 0 14px"
    height: "44px"
  frame:
    backgroundColor: "transparent"
    textColor: "{colors.ink}"
    rounded: "{rounded.frame}"
  frame-title:
    backgroundColor: "{colors.night}"
    textColor: "{colors.dim}"
    typography: "{typography.label}"
    padding: "0 8px"
  badge:
    backgroundColor: "transparent"
    textColor: "{colors.working-amber}"
    rounded: "{rounded.hairline}"
    padding: "1px 8px"
  status-line:
    backgroundColor: "#0b0f14"
    textColor: "{colors.dim}"
    height: "{spacing.status}"
  status-session:
    backgroundColor: "{colors.focus-blue}"
    textColor: "{colors.night}"
    padding: "0 14px"
---

# Design System: Condr

Scope: the marketing home page (`src/pages/[...locale]/index.astro`) and the download page (`src/pages/[...locale]/download.astro`), which share the shell in `src/layouts/Site.astro` and `src/styles/home.css`. The home page's chapters, the rebuilt app window, the status line and motion live in `src/styles/index.css`. The Starlight docs keep Starlight's theme and are outside this system.

## Overview

**Creative North Star: "The Terminal That Never Hangs Up"**

The page is set as a terminal. The ground is Condr's own night, faintly dotted like a character grid. Type is what a terminal would print: Doto's dot matrix for headlines, Martian Mono (narrowed to 87.5% width) for everything else. Controls are drawn the way a terminal draws a selected item, in inverse video. Boxes are hairline frames with their titles set into the top edge, the way btop titles a box. A tmux-style status line stays fixed at the bottom of every viewport and carries the chapters, the live agent counts and the clock.

The product runs on the page instead of being pictured. The Condr window is rebuilt in HTML and scales as one object. Inside it, and only inside it, the app keeps its own system sans and system monospace, so the window reads as a real window sitting on the terminal page. Every view in the showcase is a recreation that answers clicks and typing; real screenshots appear only for the phone. Both are always labelled for what they are.

Colour carries meaning, never decoration. Four state colours, the app's own, do all the colour work. Red is the hottest and is spent only on what needs a person. Two chapters break the night ground: Needs you is drenched in red once, rung like a terminal's visual bell, and the close (Install) is set in inverse video, ink ground with night type.

**Key Characteristics:**
- Night ground (#05070a) with a 10px dot grid; ink type; hairline frames.
- Doto dot-matrix headlines at weight 900 with round dots; Martian Mono for everything else.
- Inverse-video keys; copyable command boxes with a `$` prompt.
- Four state colours, each paired with a state dot shape; red only for what needs a person.
- One fixed status line; one inverse chapter.
- Motion eases out like ease-out-expo and arrives through the cell grid or the dot matrix.

## Colors

A near-black terminal night with ink type, where every hue is a state.

### Primary
- **Focus Blue** (focus-blue): focus rings, link hover, the hover state of every inverse key, the status line's session block, the active connection method and the Device it reaches, the current platform, and text selection.

### Secondary
- **Needs-You Red** (needs-red): Blocked and Error only: their state dots and labels, and the Needs you count in the status line.
- **Working Amber** (working-amber): Working state dots and labels, and the "Early preview" badge.
- **Done Green** (done-green): Done state dots and labels, a copy button's confirmed state, a connected Device's icon, the "simulated Session" live dot.

### Tertiary
- **Claude Clay** (claude-clay): the Claude Code mark and the Claude CLI's spinner and permission box inside the recreated Panes. It is an agent's brand colour, not a page accent. The MiniMax mark keeps its own brand pink the same way.

### Neutral
- **Night** (night): page ground, the colour of frame-title knockouts, and type on every inverse surface.
- **Surface** (surface): command boxes, the app window, the Devices' machines and their cards.
- **Raised** (raised): Panes and cards inside the app window.
- **Hover** (hover): hover fill for nav links, copy buttons and the current status-line window.
- **Hairline** (line): every frame, key outline, divider and footer rule.
- **Soft Hairline** (line-soft): row dividers inside frames and the outline drawn over screenshot edges.
- **Ink** (ink): primary text, and the ground of inverse keys and the Install chapter.
- **Dim** (dim): secondary copy beside headlines, frame titles, inactive controls.
- **Faint** (faint): prompts, labels, meta lines, unlit Doto dots, the Idle ring. It is the darkest grey that keeps 4.5:1 on Night, Surface and Raised; on a selected row small text takes Dim.

### Named Rules
**The State Is The Colour Rule.** Amber, red, green and blue mean Working, Needs you, Done and focus, everywhere on the page and in the app. A hue never appears for decoration.

**The One Hot Colour Rule.** Red is spent only on what needs a person, never as decoration.

**The Mark And Hue Rule.** A state is never colour alone. Working, Blocked and Done are filled dots, Error and Idle are rings, and every dot carries its state name as a title or a label beside it.

## Typography

**Display Font:** Doto (with ui-monospace), self-hosted, Latin subset, variable 100 to 900, `ROND` 100.
**Body Font:** Martian Mono (with ui-monospace, SF Mono, Menlo, Consolas), self-hosted, Latin subset, set at `font-stretch: 87.5%`.
**Chinese and Japanese:** headlines use `Dots zh-CN`, `Dots zh-TW` or `Dots ja`, the headlines' own characters drawn in Doto's round dots with the same weight axis (`script/dots-font.py`), so they light the same way; they are set smaller than the Latin (clamp 2rem to 3.4rem for a chapter) with a looser line, and break only between phrases. Body copy falls from Martian Mono to the system's CJK sans (PingFang, YaHei, Hiragino, Noto).
**App Fonts:** inside the rebuilt Condr window only, the system sans for UI and the system monospace for terminal output.

**Character:** a dot-matrix sign over a narrow terminal mono. The headline lights up like an LED board, and the copy reads like command output.

### Hierarchy
- **Display** (900, clamp 3rem to 7rem, 0.92): the hero headline only.
- **Headline** (900, clamp 2.4rem to 4.5rem, 0.98): every chapter headline, two to five words ending in a full stop. Under each, one sentence of copy and no more: the screenshot or demo carries the chapter.
- **Title** (800, 26 to 30px, about 1): Doto labels on selectable items: connection methods, review tabs, the Install chapter's platform keys, the step numbers.
- **Lede** (400, 17px, 1.6): the hero lede only, balanced over its lines.
- **Body** (400, 15px, 1.7): the page default.
- **Body secondary** (400, 14px, Dim): the paragraph beside a chapter headline, at most about 46em wide.
- **Label** (400, 11 to 13px, Faint or Dim): command labels, frame titles, figure captions, meta lines, the status line (11.5px). No uppercase, no tracking.
- **Key** (600, 13px): text on keys and buttons.

### Named Rules
**The Lit Headline Rule.** A Doto headline arrives by its dots growing: each letter goes from weight 120 in Faint to 900 in Ink, in reading order, 24ms apart.

**The Two Typefaces Rule.** The page uses Doto and Martian Mono only. System faces belong to the recreated app and to the macOS-style notifications drawn inside it.

## Layout

Content sits in a shell `min(1320px, 100% - 64px)` wide, narrowing to `100% - 32px` at 760px and below. Chapters lay out on a 12-column grid with a 24px gap. The default chapter head puts the headline on columns 1 to 7 and the copy on columns 8 to 12, aligned to the bottom. At 1100px and below the copy drops under the headline, and at 760px everything stacks.

The vertical rhythm is set by chapter spacing: 168px between chapters (112px on phones), 56px from a chapter head to its demo. The two full-bleed chapters, red Needs you and inverse Install, pad 120 to 128px inside (88px on phones).

The hero and the download page are centred on the page's axis, because that is where a visitor looks first: headline, one sentence, then the Download key, 60px tall, in the middle of the first screen, wearing the mark of the visitor's platform, with three outline icon keys of its height beside it: the App Store, the Android APK, and a prompt that leads to the server commands on the download page. On phones the three share a row under it. The headline shrinks on a low screen so the app window still shows. On the download page the visitor's own platform is a wide box in that place with the other three in a row under it; with no platform known, all four are equal. The chapters below keep the grid.

Five blocks: the hero with its showcase, remote Devices, the Companion, agents running agents, install. The showcase is one stage the shape of the app window (1232 by 800), as wide as the shell, under a row of Tabs in a hairline box, the selected one in inverse video with a Focus Blue progress line while they advance on their own; each Tab's one line sits right of the row. Every panel is the Condr window in another view (Agents, Panes, Tasks, Git Graph, Diff) and takes the stage's shape, so switching never moves the page; under each, one Faint line says what is simulated and what to try. Clicking or typing into a panel stops the Tabs advancing. On phones the stage takes each panel's height. Every screen reserves 32px at the bottom for the status line.

Breakpoints: 1100px (chapter heads stack), 960px (the Devices floor becomes a list), 760px (phone spacing, the header's GitHub link becomes its mark), 600px (the window drops its sidebars and keeps one Pane; the Tasks board scrolls sideways, Git Graph keeps subject and hash).

Under `prefers-reduced-motion: reduce` every animated demo shows its resting state.

## Elevation & Depth

The page is flat. Depth comes from tonal steps (night, surface, raised) and hairlines. Shadows belong only to objects drawn as physical things sitting on the page: the app window.

### Shadow Vocabulary
- **Window lift** (`box-shadow: 0 3em 8em -2em rgba(0,0,0,.8), 0 0 0 .08em rgba(255,255,255,.03)`): the rebuilt Condr window only.
- **Notification** (`box-shadow: 0 12px 32px rgba(0,0,0,.45)`): the system notification drawn over the window.
- **Red-field lift** (`box-shadow: 0 24px 60px -12px rgba(40,0,0,.55)`): objects on the Needs you field, tinted toward the red.

### Named Rules
**The Flat Page Rule.** Frames, keys, command boxes and chapters never cast shadows. Only an object the page draws as hardware or as a window does.

## Shapes

Corners are small and square-leaning. Inline marks get 2 to 3px, keys and command boxes 4px, frames and platform boxes 8px, screenshots 10px, and window-scale containers (feature screenshots, tab frame, drive) 12px. The recreated app has its own em-based radii, and phones keep their device rounding (24 to 28px). Borders are 1px hairlines everywhere. A selected item in a list or tab set swaps its top hairline for a 2px rule in Ink or Focus Blue. The frame's signature is the title knocked out of its top edge on the ground colour.

## Components

### Buttons (Keys)
- **Shape:** gently squared (4px), 44px tall, 1px Hairline outline.
- **Primary:** inverse video, Ink ground with Night type, 600 weight at 13px, an optional 16px square-capped stroke icon. Used for Download and the header's Download link. The one Download in the middle of a page is 60px tall at 16px.
- **Hover / Focus:** primary turns Focus Blue. Outline keys move their border to Ink. Pressing nudges the key down 1px, which is dropped under reduced motion. Focus is a 2px Focus Blue outline offset 3px.
- **Outline:** transparent with a Hairline border, and an optional Faint `kbd` shortcut beside the verb (Split Right ⌘D).
- **Dark key:** on the inverse Install chapter: a Night key 88px tall with the platform in Doto at 26px over a Dim build line. The visitor's own platform gets a Focus Blue inset ring.
- **Labels are the product's real verbs:** Download, Split Right, Close Pane, Close window.

### Command box
- **Style:** Surface ground, Hairline border, 4px radius, an optional Faint label line above, then a Faint `$` (or `>` on Windows) prompt that can't be selected, the command at 12.5px, and a 34px copy button.
- **State:** the copy button fills Hover on hover and turns Done Green with Night icon once copied. On the inverse chapter the box becomes a translucent night tint with night-alpha text.

### Frame
- **Style:** 1px Hairline, 8px radius, no fill. A Dim 12px title sits in the top edge on the ground colour, with its first word in bold Ink (`condr server · keeps running`). A frame that stands for the Server takes Focus Blue for its border and title.
- **Use:** the Drive chapter (its Doto headline set into the edge), the Devices' cards, download platform boxes.

### State dot
- **Style:** a 0.62em circle. Filled Amber for Working, Red for Blocked, Green for Done. A 0.14em inset ring in Red for Error and in Faint for Idle. On the red field, dots get an Ember Black outline so they stay visible.

### Badge
- **Style:** a 1px currentColor outline, 3px radius, 11px at 600, Working Amber. It is used only for preview status ("Early preview").

### Navigation
- **Header:** brand, then the language globe, Docs, GitHub and an inverse Download key, 72px tall (60px on phones), scrolling away with the page. Links are Dim, and on hover go Ink on Hover. A 32px globe, no label, opens the language menu, a Hairline popover on Surface naming each language in itself. On phones GitHub is its mark alone, and the brand is the logo alone where its name does not fit.
- **Status line:** fixed to the bottom, 32px, ground #0b0f14 with a #21262d top rule, 11.5px. It reads left to right: a Focus Blue `condr` session block, the numbered chapter windows (the current one on Hover with a blue tmux `*`), live Working, Needs you and Done counts with dots, the clock, and an inverse Download block. Transient messages from the demo replace the window list in Focus Blue.

### The Condr window (signature)
The app rebuilt in HTML as one window (`AppWindow.astro`), the same window in every view but Panes. Title bar with traffic lights, a left sidebar toggle, the open Workspace's Tabs and a + that opens a Terminal Tab; the right sidebar toggle at the far end. The left sidebar: Search (Shift twice) and Tasks on top, Needs you when anyone does, then each Device's Workspaces, only the open one listing its agents. The right sidebar is Files, Changes and History behind a strip of icons: a file opens a Preview Tab, a change opens Diff, a commit expands to its files and "Show in Git Graph". Everything is a button that does what the app does: Workspaces, agents, Tabs, zoom, Task cards, Git Graph refs, hashes and filters, Diff's Unified and Split and its folds. A Pane's input line takes typing and the agent answers that it is simulated; "1. Yes" in a permission box answers it; a Terminal Tab runs a handful of commands against the demo's files. When an agent off screen finishes or needs you, a notification slides in at the window's top right, at most one every 25 seconds. Every length is in em of a unit that follows the frame's width (13px at 1280px), so it scales as one object. Panes are Raised with a #30363d border and 0.5em radius. The focused Pane takes a Focus Blue border, and Pane screens use the app terminal face. The window is always labelled as a simulated Session, with a row of chips under it naming things to try. Its traffic lights are drawn, not controls.

### The Devices floor
One isometric line drawing (`src/scripts/floor.ts`, SVG strings made at build time): each Device is a machine of its own kind on a marked pad, a cabinet, a mini, a tower with its fans showing, the laptop with the Condr window open, the phone. Conveyors carry crates of work from the machines to the laptop. Lines are grey on Surface; nothing is lit but by an agent's state: LEDs, fans and the laptop's rows follow the lists beside each machine through `:has()`, and the phone turns red while someone needs you. The connection method picked above outlines its Device in Focus Blue. No lamps or stands beyond the machines themselves. It runs only on screen, and rests under reduced motion.

### Motion
One easing, `cubic-bezier(.16, 1, .3, 1)` (ease-out-expo). Hovers take 150ms, state slides 300 to 560ms, Pane splits and layout moves 520 to 700ms. Headlines light dot by dot. Screenshots resolve through an 8px dot-matrix mask over 900ms. Rows that change slide into place (FLIP). Each demo pauses when off screen, and every animation has a reduced-motion resting state.

## Do's and Don'ts

### Do:
- **Do** set every headline in Doto at weight 900 with `ROND` 100, end it with a full stop, and light it dot by dot.
- **Do** set all other page text in Martian Mono at `font-stretch: 87.5%`, and keep system faces inside the recreated app.
- **Do** draw controls in inverse video (Ink on Night) with Focus Blue as their hover, and label them with Condr's real verbs.
- **Do** frame grouped content with a 1px Hairline box and its title set into the top edge.
- **Do** pair every state colour with its dot shape and its name.
- **Do** keep the status line fixed and reserve 32px for it at the bottom of every layout.
- **Do** label anything simulated as simulated, and use real screenshots and real CLI commands as proof.
- **Do** give every motion a still resting state under `prefers-reduced-motion: reduce`.

### Don't:
- **Don't** use a hue for decoration. Amber, red, green and blue are states and focus only.
- **Don't** spend Needs-You Red on anything a person doesn't need to act on, and don't drench a second chapter in it.
- **Don't** put shadows on frames, keys, command boxes or chapters. Shadows are for drawn windows and hardware.
- **Don't** set a third typeface on the page, and don't use a system face for a headline.
- **Don't** add small labels above headlines. A chapter opens with its Doto headline.
- **Don't** invent testimonials, counts, logos or benchmarks to fill a chapter.
