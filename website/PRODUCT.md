# Product

<!-- impeccable:product-schema 1 -->

Inferred from the repository (README.md, AGENTS.md, CONTEXT.md, docs) on 2026-11-28; the owner delegated the interview ("想怎么做就怎么做") rather than answering it.

## Platform

web

## Users

Developers who run several command-line coding agents at once (Claude Code, Codex, OpenCode and others), often some of them on a remote build or GPU machine, and who today juggle terminal tabs, tmux and SSH sessions to keep track of which agent is working, finished, or stuck waiting for an answer. They evaluate Condr on condr.dev from a desktop browser, and come back to it from a phone.

## Product Purpose

Condr is a native desktop app (Windows, macOS, Linux) plus a mobile Companion (iOS, Android) for running many agents together. A background Server owns every terminal, agent and Session; the desktop app is only a view that attaches to one or more Servers, local or remote. Closing the window, sleeping the laptop or losing the network never stops an agent. Success on the site: a visitor understands that and downloads the app or runs the install command.

## Positioning

The workspace for coding agents, built so they never hang up: the Server and the window are separate programs, so the work outlives the view: reconnect from any machine or the phone and pick up exactly where it was. Every local and remote agent shows in one window with its live state (Working, Blocked, Done, Error), detected from the agent CLI itself, never guessed from screen text. Native from end to end, written in Rust on GPUI with Ghostty's terminal core; no Electron, no webview.

## Operating Context

- Embeds each vendor's own agent CLI in a real terminal Pane, or in a Chat, a native conversation interface over the CLI's structured protocol (ADR 0115); Condr never runs its own conversation or tool loop.
- Workspaces, Tabs and split Panes; any Tab, Workspace or Device can open in a window of its own on another display.
- Left sidebar: every Device's Workspaces and agents; Needs you lists agents waiting for approval or stopped on an error, with what they said; OS notifications when an agent finishes.
- Right side: Changes, Diff, Preview (edit and save, remote too), Git History, Git Graph, Files with uploads and downloads, Ports forwarding a remote dev server to localhost.
- Tasks board for agent work (ADR 0068).
- Teams on the Experts page: started in a Workspace, a Team opens a group chat where the person and agents of any vendor with a Chat work together (ADR 0120).
- Worktrees Condr creates and removes: from any branch, copying `.worktreeinclude`'s ignored files, running the repository's setup and teardown, and run configurations in the title bar (ADR 0083–0088).
- Remote Devices over SSH (system OpenSSH), TCP (Noise_IKpsk2, paired with a one-time invite) and P2P (hole punching, encrypted relay fallback).
- The `condr` CLI lets agents drive Condr: create Panes, hand out tasks across Panes, talk to other agents.
- Find in a Pane's whole history, screenshots pasted into an agent on another machine in one step.

## Capabilities and Constraints

- Supported agent CLIs (assets/agents/): Claude Code, Codex, OpenCode, Pi, OMP, Antigravity, Grok, Cursor, Copilot, Kimi, Qwen Code, Goose, Kilo Code, CodeBuddy, MiniMax, Mistral Vibe, Qoder, MiMo Code, and any other terminal program.
- Platforms: macOS Apple silicon (.dmg), Windows x86_64 (.exe), Linux x86_64 / arm64 (AppImage); headless Server by `curl -fsSL https://condr.dev/install.sh | sh` or `irm https://condr.dev/install.ps1 | iex`; Companion on the App Store (iOS 26+) and APK (Android 10+), early preview.
- Version 0.x. The site, the docs and the README carry no "public preview" notice (owner decision, 2026-11-29); the Companion is still labelled an early preview.
- Apache-2.0, open source at github.com/condrdev/condr.
- The homepage and download page are in English, Simplified Chinese, Traditional Chinese and Japanese; docs are English and Simplified Chinese. The app window recreated on the homepage stays English.

## Brand Commitments

- Name Condr (short for conductor). Logo: a C built from three bars, `assets/brand/condr.svg`, light on near-black.
- Tagline: "The workspace for coding agents." (2026-11-29, replacing "Agents that never hang up"; the README's Chinese is 编程 Agent 的工作台.) Lede: "One window for every agent, local and remote. Disconnect anytime, pick up where you left off."
- Product copy follows the root README; interface terms follow CONTEXT.md (Device, Workspace, Tab, Pane, Agent, Needs you, Companion).
- Voice: plain, concrete, what a user notices; no hype words.

## Evidence on Hand

- Real app screenshots rendered offscreen from the GUI: `assets/screenshots/` (hero, needs-you, panes, tasks, git-graph, beside, diff, preview, history, ports, transfers, screen-main, screen-diff, screen-main-diff) and hand-taken Companion screens (phone-welcome, phone-agents, phone-device).
- Agent CLI marks: `assets/agents/*.svg` (see NOTICE).
- No testimonials, customer logos, star counts, user numbers or benchmarks exist; none may be invented.

## Product Principles

- The work outlives the window: every surface should make persistence felt, not just stated.
- Show state, not noise: what needs a person comes first.
- Official CLIs only: Condr wraps the agents people already use instead of replacing them.
- Native and light: no Electron, no webview, nothing a visitor would call bloat.

## Accessibility & Inclusion

Respect prefers-reduced-motion everywhere motion is used; content stays visible and readable without script.
