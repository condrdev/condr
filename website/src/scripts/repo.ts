// What each Workspace's repository holds in the demo: its files, for Files, Preview and the
// Terminal Tab's `ls`, and its commits, for History and `git log`. condr's changed files come from
// diff.ts and admin-dashboard's commits from graph.ts, so every view tells the same story.
import { FILES as CHANGED } from "./diff";
import { COMMITS } from "./graph";

/** A file's text, or "" for one of condr's changed files, whose text its diff gives. */
export const FILES: Record<string, Record<string, string>> = {
  condr: {
    "README.md": `# Condr

The workspace for coding agents. One window for every agent, local and remote.

## Install

    curl -fsSL https://condr.dev/install.sh | sh

## Build

- Rust and Zig, at the versions mise names
- \`cargo run -p condr-gui\` runs the app against this machine's Server`,
    "Cargo.toml": `[workspace]
members = ["crates/*"]
resolver = "3"

[workspace.package]
version = "0.3.4"
edition = "2024"
license = "Apache-2.0"`,
    ...Object.fromEntries(CHANGED.map((f) => [f.path, ""])),
  },
  "admin-dashboard": {
    "README.md": `# admin-dashboard

Orders, statistics and exports for the shop's admins.

    pnpm install
    pnpm dev`,
    "package.json": `{
  "name": "admin-dashboard",
  "private": true,
  "scripts": { "dev": "vite", "test": "vitest" },
  "dependencies": { "react": "^19.0.0" }
}`,
    "src/pages/Orders.tsx": `export function Orders() {
  const [size, setSize] = useStoredState("orders.pageSize", 50);
  const rows = useOrders({ size });
  return <OrdersTable rows={rows} onSize={setSize} export />;
}`,
    "src/lib/export.ts": `export async function* ordersCsv(range: Range) {
  yield "id,date,total\\n";
  for await (const o of streamOrders(range)) yield \`\${o.id},\${o.date},\${o.total}\\n\`;
}`,
    "src/api/totals.ts": `export function weeklyTotals(range: Range) {
  return cache.wrap(key("totals", range), HOUR, () => query(range));
}`,
  },
  dotfiles: {
    "README.md": `# dotfiles

Shell, editor and git settings, linked into place by install.sh.`,
    ".zshrc": `export EDITOR=nvim
eval "$(mise activate zsh)"
alias gs="git status"`,
  },
  "ml-pipeline": {
    "README.md": `# ml-pipeline

Training and evaluation for the image classifier.

    python train.py --steps 1000`,
    "train.py": `def main(args):
    loader = make_loader(args.batch_size, decode_on="gpu")
    for step, batch in enumerate(loader):
        loss = model.train_step(batch)
        if step % 100 == 0:
            log(step, loss)`,
  },
  blog: {
    "README.md": `# blog

Posts in posts/, built with Astro.`,
    "posts/release-notes.md": `# Release notes

- Ports: forward a remote port from a form
- Tasks: every agent on one board`,
  },
};

export interface HistoryCommit {
  hash: string;
  subject: string;
  author: string;
  date: string;
  files: string[];
}

export const HISTORY: Record<string, HistoryCommit[]> = {
  condr: [
    { hash: "a1c93f0e", subject: "Ports: list each Device's forwards", author: "Sam Rivera", date: "2026/11/18 09:12", files: ["crates/condr-gui/src/app/ports.rs"] },
    { hash: "7be2d415", subject: "GUI state: keep the right sidebar's width", author: "Mia Chen", date: "2026/11/17 17:40", files: ["crates/condr-gui/src/app/gui_state.rs"] },
    { hash: "3f9a0c62", subject: "Release 0.3.4", author: "Mia Chen", date: "2026/11/17 11:05", files: ["Cargo.toml"] },
    { hash: "d04e7b19", subject: "README: the install command for servers", author: "Jo Park", date: "2026/11/16 15:22", files: ["README.md"] },
  ],
  "admin-dashboard": COMMITS.map((c) => ({ hash: c.hash, subject: c.subject, author: c.author, date: c.date, files: c.files.map(([, path]) => path) })),
};
