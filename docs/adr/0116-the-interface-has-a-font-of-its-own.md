# The Interface Has a Font of Its Own

Status: accepted 2026-12-29. Amends ADR 0101, whose terminal font was the interface's monospace too, and ADR 0115, whose one font size was the terminals', the code's and the Chats'.

One size for terminals, code and Chats meant that a Chat could not be larger than the terminals, and that its words followed a setting named after a terminal. The interface around them had no font to choose at all. Inline monospace mixed the two: a path or a hash took the terminal's family at the interface's size, so it followed neither setting.

## Decision

**There are two fonts, each a family and a size.** Settings > Appearance has a group for each.

| | Interface font | Terminal and code font |
| --- | --- | --- |
| Config | `[client.interface]` | `[client.terminal]` |
| Keys | `font_family`, `font_size` | `font_family`, `font_size` |
| Default family | the system's interface font | JetBrains Mono NL (ADR 0101) |
| Default size | 14 px | 14 px |
| Sizes | 10 to 24 px | 6 to 24 px |

**One rule says which a text takes.** Content in a block of its own that is code or a terminal takes the terminal and code font, family and size: terminals, the Preview and Diff Panes, code blocks, diffs, a command and its output, and the fields that hold a command or a script. Everything else takes the interface font, family and size: the interface, what a Chat says in words, rendered Markdown, and every inline name in them, such as a path, a hash, a pairing code or a port. Nothing takes the family of one and the size of the other.

**A Chat is part of the interface.** It has no rem of its own any more. Its composer, buttons and menus have the size of the ones around it.

**The interface's size is that of its ordinary text**, `text_sm`, and the rem follows from it: 14 px is Kit's rem of 16. Every length in `rems` grows with it. The title bar, the Pane headers, the right strip and Git Graph's rows and columns were in pixels and now grow too. The title bar stays at least 36 px, the height the window's own controls need. The widths a person drags stay in pixels.

**A default is not written down**, and a family that cannot be drawn gives way to its font's default with the reason under the dropdown, as ADR 0101 decided for the terminal's. The interface's default is the system font, which may be a different one on each desktop: it is what the rest of the desktop looks like, and it has the person's language.

**Both sizes end at 24 px.** The terminal's went to 72. A larger size already saved is drawn at 24.

**Kit's `Diff` is drawn at a rem of 16.** It takes its text size as the rem times the theme's monospace size, so at any other rem a diff would follow the interface's size too. `widgets/code_diff.rs` is the one place that knows.

**First-run setup** (ADR 0105) asks for the terminal and code font size alone. The interface's default is the system's.

## Considered

- **A size for Chats beside the other two:** a third size for text that reads like the interface's.
- **Inline code in the terminal's family at the interface's size**, as most editors draw Markdown: the mix this removes. In a language Condr's monospace lacks, it would also draw from two fonts within a line.
- **`[client.appearance]` for the interface's font:** `[client] appearance` is already the theme's name.
- **Renaming `[client.terminal]` font keys:** they say where the font is used first, and a rename would lose the saved ones.
- **Cleaning up `[client.code] font_size`:** nothing reads it, and unread keys were left alone before.
- **Keys that change a size:** nobody asked for them yet.

## Consequences

A Chat's text goes back to 14 px for whoever had enlarged the terminals' size for it, until they set the interface's. Kit gives some lengths in pixels, its table cells' padding and its window controls among them, and those do not grow. The Companions are unchanged.

## Tests

The Settings test picks, misses and resets a family and steps a size for each font, and finds the other font as it was. The config test reads and writes the two tables apart and clamps what is out of range. A Chat's buttons follow the interface's size and not the code's, and a command's output the reverse. A diff keeps its size at another interface size. The offscreen screenshots show a Chat with each font changed, and Settings at 10 and 24 px.
