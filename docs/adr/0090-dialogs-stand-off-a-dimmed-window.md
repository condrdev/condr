# Dialogs Stand Off a Dimmed Window

Status: accepted 2026-12-03. Amends ADR 0062's shades for menus, dialogs and secondary surfaces in a dark scheme.

Dialogs ran into what was behind them. Kit draws a dialog on the panes' own background over a scrim of 20% black (5% in a light scheme), and its shadows are 10% black, which a dark background swallows: a dialog over a full terminal was the terminal's colour on the terminal's colour, with the terminal's text still bright around it. Menus were 6% lighter than the panes in a dark scheme, held apart by a faint ring. The ask was a blurred backdrop.

**No blur.** GPUI blurs only the desktop behind a translucent window (`WindowBackgroundAppearance::Blurred`). Its scene has quads, shadows, paths and sprites, and no primitive that blurs what the window has already drawn, nor does Kit offer one; Zed's own dialogs are not blurred. Adding one means forking GPUI's renderers on macOS, Windows and Linux, against declaring only `gpui-kit`. What blur is for, keeping the content behind from competing with the dialog, a stronger scrim does.

**A dimmed window.** Condr's theme sets Kit's `overlay`, which it had left at Kit's default: 55% black in a dark scheme, 30% in a light one. A terminal's text behind a dialog keeps under half its brightness, and a light scheme's white dialog sits on grey. The values were picked from offscreen screenshots of a dialog over a full terminal at 40%, 55% and 70% dark and 20%, 30% and 40% light.

**Dialogs on the menus' surface.** Every modal dialog, the Command Palette and confirmations included, opens through `ModalDialogs::open_modal` or `open_alert` in `condr-gui/src/widgets/dialogs.rs`, which lays it on `popover` rather than Kit's pane background. The Command Palette already did so for its own list.

**A dark scheme's menus a step lighter.** Menus and dialogs are 10% lighter than the background, not 6%, and secondary surfaces (buttons, key caps, muted fills) 13%, not 9%, so they still show inside a dialog. A light scheme keeps its menus on the background itself, set apart by the scrim and its shadow. Menus, popovers, selects, tooltips, toasts and the find bar take no scrim: they stand off by that lighter surface.

Declined: a backdrop blur through a GPUI fork; a scrim of the background's own colour, which looks most like frosted glass but leaves a light scheme's white dialog on a whitened window, apart only by its shadow; a scrim under menus and popovers, heavy for a menu and unlike the platforms; and asking Kit to change its defaults, since Condr owns its theme and the scrim is one token in it.

Tests: in a dark scheme a dialog is lighter than the panes and a secondary button lighter than the dialog, a light scheme's secondary surface is darker than its dialog, and both set a scrim. The offscreen screenshots show Create Worktree, a confirmation in both modes, the Command Palette, the Run widget's menu and a toast.
