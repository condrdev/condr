# Terminals Draw with a Bundled JetBrains Mono

Status: accepted 2026-12-15.

A Pane drew with Kit's platform monospace: Menlo on macOS, Consolas on Windows, DejaVu Sans Mono on Linux, or whichever stand-in Kit found when that one was missing. The same Pane looked different on each desktop, and Consolas is narrower, so the same window held more columns on Windows. The Android Companion already bundles JetBrains Mono for this reason (ADR 0048). The family was a text field, so a person had to know a font's exact name, and a name the machine lacked drew in GPUI's fallback, a proportional font that breaks the grid.

## Decision

**The GUI bundles JetBrains Mono NL 2.304 and makes it the default terminal font.** It ships the four static faces the terminal draws (regular, bold, italic, bold italic), about 0.85 MB, and adds them to each App's text system with `add_fonts` before the first Pane renders, under the font's real family name, `JetBrains Mono NL`. The default size stays 13 px.

**NL is the face without ligatures.** The terminal shapes each cell alone, so ligatures never form there. The Preview and Diff Panes shape whole lines in the same font, and `->` or `!=` would turn into one glyph. IntelliJ, VS Code and the Companion keep ligatures off, so Condr bundles the face that has none and needs no code to turn them off.

**The terminal font stays the interface's monospace.** Git Graph's hashes, pairing codes, paths and code blocks change with it, as they did before.

**The family is a dropdown, as herdr's is.** Settings > Appearance > Font is a searchable Select of the same kind as the color schemes. Default (JetBrains Mono NL) comes first, then every family the text system lists, all of them rather than only monospace ones: telling them apart by glyph widths misjudges fonts such as Lantinghei TC. macOS's hidden families, whose names start with a dot, are left out. Each entry and the closed field draw in their own font. The families are listed off the UI thread when Settings opens, since listing them takes about a tenth of a second; until then the dropdown holds Default and the family in use. Its reset button goes back to Default. `config.toml` still takes any name.

**Default is not written down.** Default is an empty family, so `[client.terminal] font_family` is saved only when a family is picked, and a later default reaches whoever never chose one. Picking JetBrains Mono NL by name saves it, and it stays when the default changes. A family already saved, often Menlo, Consolas or DejaVu Sans Mono written alongside a size change, stays until the person resets it: one of them may have been chosen.

**A family that cannot be drawn gives way to the default.** One the machine lacks, asked as Kit asks it (it resolves to the same font as a name nothing installs), draws as JetBrains Mono NL, and the Font row says so under the dropdown. The saved name stays, so the font comes back once it is installed.

**On Linux, so does a family swash would panic on.** GPUI on Linux draws an embedded bitmap at its exact size before the outline, through swash, and swash 0.2 panics on a byte-aligned EBDT mask of 1, 2 or 4 bits a pixel that is zero pixels wide (dfrg/swash#139; the fixes, #140 and #145, are not merged, and 0.2.11 lacks them). Anonymous Pro stores its space so at 10 to 13 ppem, so the dropdown's own row, which draws the name, would end the GUI. Condr reads every installed face with `fontdb` as GPUI's Linux text system does and checks each EBDT glyph with `skrifa`, once per process off the UI thread, as herdr-gpui does. A family with such a face is left out of the dropdown, and a saved one draws as the default with its own line under the dropdown. A Linux GUI with a family saved draws the default until that scan answers, then the family. macOS and Windows draw through CoreText and DirectWrite and apply a family at once. Both crates are already in the build through GPUI's SVG rendering. The check goes once a swash with the fix reaches GPUI.

The Companions are unchanged. iOS draws with SF Mono, the only monospace an iPhone has, and Android keeps its two variable files.

## Considered

- **Variable files, as Android has:** about 300 KB less, but whether `Font::bold()` picks the 700 instance through CoreText, DirectWrite and cosmic-text was never checked. Zed bundles static faces.
- **JetBrains Mono with its ligatures:** the name people know, at the cost of ligatures in Preview and Diff, or code to turn them off wherever the monospace is shaped.
- **A hidden family name, as Zed's `.ZedMono`:** keeps the bundled copy apart from an installed one, but the field would show a name nobody can type.
- **Monospace families only:** detection by glyph widths misjudges some fonts, and herdr lists them all.
- **Patching swash:** a vendored swash with the three-line fix, or a `[patch]` on PR #145's commit, fixes the cause, fallback fonts included, but puts 26 000 lines in the repository or ties the build to a fork's commit.
- **Checking at start-up before the first frame:** safe, but every Linux start with a family saved would wait for the scan; herdr-gpui checks in the background and lets its first frames draw the family, which can still crash.

## Consequences

The GUI binary grows by the font. At the same size, Windows shows about 9% fewer columns than with Consolas. On Linux, a family with a bitmap swash cannot draw stays unusable until swash is fixed, even where its other strikes would draw.

## Tests

The Settings test saves a family, then the default, and finds `font_family` gone from the file while `font_size` stays. It picks JetBrains Mono NL by name, then a family no machine has, which stays chosen while the theme's monospace is the default and the reason is Not installed, and resets to Default with the row's button. Fonts built by hand with one EBLC/EBDT strike: a zero-width byte-aligned mask at 1, 2 and 4 bits is undrawable; a wider glyph, a packed one, an 8-bit one, the bundled font and bytes that are no font are not. swash 0.2.10 panics on exactly the first three. The offscreen screenshots show the font in the Panes and the Font dropdown. By hand on Windows: the list, localized family names included, and bold and italic in a Pane. On a Linux desktop: Anonymous Pro installed and saved, Condr starts, Settings opens without crashing, the terminal draws JetBrains Mono NL with the Linux line under the dropdown, and Anonymous Pro is not listed.

> ADR 0115: the default size is 14 px.

> ADR 0116: the interface has a font of its own, and the terminal's is no longer its monospace: hashes, pairing codes and paths take the interface's. Code blocks, diffs and commands still take the terminal's, now with its size.
