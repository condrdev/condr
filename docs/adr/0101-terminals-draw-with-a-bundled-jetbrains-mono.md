# Terminals Draw with a Bundled JetBrains Mono

Status: accepted 2026-12-15.

A Pane drew with Kit's platform monospace: Menlo on macOS, Consolas on Windows, DejaVu Sans Mono on Linux, or whichever stand-in Kit found when that one was missing. The same Pane looked different on each desktop, and Consolas is narrower, so the same window held more columns on Windows. The Android Companion already bundles JetBrains Mono for this reason (ADR 0048).

## Decision

**The GUI bundles JetBrains Mono NL 2.304 and makes it the default terminal font.** It ships the four static faces the terminal draws (regular, bold, italic, bold italic), about 0.85 MB, and adds them to each App's text system with `add_fonts` before the first Pane renders, under the font's real family name, `JetBrains Mono NL`. That name is what the Settings field shows and what `config.toml` takes. The default size stays 13 px.

**NL is the face without ligatures.** The terminal shapes each cell alone, so ligatures never form there. The Preview and Diff Panes shape whole lines in the same font, and `->` or `!=` would turn into one glyph. IntelliJ, VS Code and the Companion keep ligatures off, so Condr bundles the face that has none and needs no code to turn them off.

**The terminal font stays the interface's monospace.** Git Graph's hashes, pairing codes, paths and code blocks change with it, as they did before.

**The default is not written down.** `[client.terminal] font_family` is saved only when it names a family other than the default, so a later default reaches whoever never chose one. A family already saved, often Menlo, Consolas or DejaVu Sans Mono written alongside a size change, stays until the person resets it: one of them may have been chosen.

The Companions are unchanged. iOS draws with SF Mono, the only monospace an iPhone has, and Android keeps its two variable files.

## Considered

- **Variable files, as Android has:** about 300 KB less, but whether `Font::bold()` picks the 700 instance through CoreText, DirectWrite and cosmic-text was never checked. Zed bundles static faces.
- **JetBrains Mono with its ligatures:** the name people know, at the cost of ligatures in Preview and Diff, or code to turn them off wherever the monospace is shaped.
- **A hidden family name, as Zed's `.ZedMono`:** keeps the bundled copy apart from an installed one, but the field would show a name nobody can type.

## Consequences

The GUI binary grows by the font. At the same size, Windows shows about 9% fewer columns than with Consolas.

## Tests

The Settings test saves a family, then the default, and finds `font_family` gone from the file while `font_size` stays. The offscreen screenshots show the font in the Panes. By hand on Windows and Linux: bold and italic text in a Pane draws in their own faces.
