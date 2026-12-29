//! The interface's colours, derived from a terminal colour scheme so the sidebars, bars,
//! menus and dialogs sit in the palette of the terminals they frame (ADR 0062). The
//! proportions follow herdr-app's `resolve()`; Kit derives every token not set here from
//! the ones that are.

use gpui_kit::component::theme::ThemeConfig;
use serde_json::json;

use crate::terminal_element::{TerminalPalette, rgb_value};

/// Interface text: a neutral near-white or near-black, as some schemes tint their own
/// foreground.
const DARK_TEXT: u32 = 0xeeeeef;
const LIGHT_TEXT: u32 = 0x1b1b1e;
/// WCAG 2's ratio for body text, which secondary text keeps too.
const MINIMUM_CONTRAST: f32 = 4.5;
/// The OKLCH lightness a light interface's accent and state colours keep to. A light scheme
/// darkens its ANSI yellow until it reads as text on white, GitHub's to brown, too dark for a
/// dot or a graph line; the floor is GitHub Primer's attention text, the ceiling VS Code's
/// light warning icon.
const LIGHT_STATE_LIGHTNESS: (f64, f64) = (0.55, 0.66);
/// A dark interface's: only a floor, as some dark schemes keep a blue or a red too dark to
/// see on their own background (Builtin Dark's blue is 1.9:1). The default palette's
/// colours all sit above it.
const DARK_STATE_LIGHTNESS: (f64, f64) = (0.65, 1.);

/// Whether a scheme is a light one, by its background.
pub(crate) fn is_light(palette: &TerminalPalette) -> bool {
    let background = rgb_value(palette.background);
    let channel = |shift: u32| ((background >> shift) & 0xff) as f32 / 255.;
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0) > 0.5
}

/// The Kit theme for `palette`, light or dark as the scheme is. The terminals' background
/// is the interface's too; a dark scheme's bars are a shade darker and its menus a shade
/// lighter, a light scheme's are the background itself, and lines and hovers a faint wash
/// of the text colour.
pub(crate) fn theme_config(name: &str, palette: &TerminalPalette) -> ThemeConfig {
    let terminal = palette.colors();
    let background = terminal.background;
    let light = is_light(palette);
    let text = if light { LIGHT_TEXT } else { DARK_TEXT };
    let state = |index: usize| state_color(terminal.ansi[index], light);
    let (chrome, popover, raised) = if light {
        // Grey bars around white panes read as a layer above them; bars of the panes'
        // own white, divided by lines, keep the panes the page.
        (background, background, mix(background, 0, 0.035))
    } else {
        // Menus and dialogs a step above the panes so they stand off them, and secondary
        // surfaces (buttons, keys) a step above those, or they vanish inside a dialog.
        (
            mix(background, 0, 0.32),
            mix(background, 0xffffff, 0.10),
            mix(background, 0xffffff, 0.13),
        )
    };
    let (hover, selected, border, input) = if light {
        ("#0000000c", "#00000012", "#00000017", "#00000026")
    } else {
        ("#ffffff0e", "#ffffff17", "#ffffff18", "#ffffff24")
    };
    let surfaces = [background, chrome, popover];
    let foreground = legible(text, &surfaces, light);
    let muted = legible(
        mix(background, text, if light { 0.66 } else { 0.6 }),
        &surfaces,
        light,
    );
    let accent = state(4);
    // Whichever reads better on the accent: a light scheme's blue can be pale.
    let on_accent = if contrast(background, accent) >= contrast(foreground, accent) {
        background
    } else {
        foreground
    };
    let ansi = |index: usize| hex(state(index));
    let config = json!({
        "name": name,
        "mode": if light { "light" } else { "dark" },
        "colors": {
            "background": hex(background),
            "foreground": hex(foreground),
            "border": border,
            "input.border": input,
            "ring": hex(mix(background, text, 0.7)),
            // The accent, where a scheme's own selection, often its background's near
            // twin, vanished in half the schemes. At 30%: Kit paints a theme's selection
            // as given, under the text.
            "selection.background": format!("{}4d", hex(accent)),
            "muted.background": hex(raised),
            "muted.foreground": hex(muted),
            "popover.background": hex(popover),
            "popover.foreground": hex(foreground),
            // The scrim under a modal dialog. Kit's 20% (5% light) left a terminal's text
            // competing with the dialog over it.
            "overlay": if light { "#0000004d" } else { "#0000008c" },
            "primary.background": hex(accent),
            "primary.foreground": hex(on_accent),
            "secondary.background": hex(raised),
            "secondary.foreground": hex(foreground),
            // Kit's own is the secondary surface pressed: on a dark menu, the menu itself.
            "switch.background": hex(mix(background, text, if light { 0.14 } else { 0.25 })),
            "accent.background": selected,
            "accent.foreground": hex(foreground),
            "list.hover.background": hover,
            "list.active.background": selected,
            "sidebar.background": hex(chrome),
            "sidebar.foreground": hex(foreground),
            "sidebar.border": border,
            "sidebar.accent.background": selected,
            "sidebar.accent.foreground": hex(foreground),
            "title_bar.background": hex(chrome),
            "title_bar.border": border,
            "tab_bar.background": hex(chrome),
            "status_bar.background": hex(chrome),
            "status_bar.border": border,
            "window.border": border,
            "base.red": ansi(1),
            "base.green": ansi(2),
            "base.yellow": ansi(3),
            "base.blue": ansi(4),
            "base.magenta": ansi(5),
            "base.cyan": ansi(6),
        },
    });
    serde_json::from_value(config).expect("a derived theme is a valid Kit theme")
}

/// `color`, pushed towards white (black on a light scheme) until it keeps
/// [`MINIMUM_CONTRAST`] on every one of `surfaces`.
fn legible(color: u32, surfaces: &[u32], light: bool) -> u32 {
    let extreme = if light { 0 } else { 0xffffff };
    (0..=20)
        .map(|step| mix(color, extreme, step as f32 / 20.))
        .find(|&candidate| {
            surfaces
                .iter()
                .all(|&surface| contrast(candidate, surface) >= MINIMUM_CONTRAST)
        })
        .unwrap_or(extreme)
}

/// `color` moved into [`LIGHT_STATE_LIGHTNESS`] or [`DARK_STATE_LIGHTNESS`], keeping its
/// hue and its chroma in proportion to its lightness so a brown comes back amber, then
/// trimmed of chroma until sRGB can show it.
fn state_color(color: u32, light: bool) -> u32 {
    let [lightness, a, b] = oklab(color);
    let (low, high) = if light {
        LIGHT_STATE_LIGHTNESS
    } else {
        DARK_STATE_LIGHTNESS
    };
    let target = lightness.clamp(low, high);
    if target == lightness {
        return color;
    }
    let scale = if lightness > 0. {
        target / lightness
    } else {
        0.
    };
    (0..=50)
        .find_map(|step| {
            let chroma = scale * (1. - f64::from(step) / 50.);
            from_oklab([target, a * chroma, b * chroma])
        })
        .expect("a grey is in gamut")
}

/// Björn Ottosson's Oklab, `[lightness, a, b]`.
fn oklab(color: u32) -> [f64; 3] {
    let [r, g, b] = linear(color).map(f64::from);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

/// The sRGB colour of an Oklab one, or `None` when it is outside sRGB.
fn from_oklab([lightness, a, b]: [f64; 3]) -> Option<u32> {
    let l = (lightness + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (lightness - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (lightness - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    let channels = [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ];
    let in_gamut = channels
        .iter()
        .all(|channel| (-1e-4..=1. + 1e-4).contains(channel));
    in_gamut.then(|| {
        channels
            .iter()
            .zip([16, 8, 0])
            .fold(0, |value, (channel, shift)| {
                let channel = channel.clamp(0., 1.);
                let encoded = if channel <= 0.0031308 {
                    12.92 * channel
                } else {
                    1.055 * channel.powf(1. / 2.4) - 0.055
                };
                value | ((encoded * 255.).round() as u32) << shift
            })
    })
}

/// `a` moved `t` of the way to `b`, channel by channel.
fn mix(a: u32, b: u32, t: f32) -> u32 {
    [16, 8, 0].iter().fold(0, |value, shift| {
        let (from, to) = (((a >> shift) & 0xff) as f32, ((b >> shift) & 0xff) as f32);
        value | (((from * (1. - t) + to * t).round() as u32) << shift)
    })
}

/// WCAG 2's contrast ratio, 1 to 21.
fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn luminance(color: u32) -> f32 {
    let [r, g, b] = linear(color);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// `color`'s linear-light sRGB channels.
fn linear(color: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| {
        let value = ((color >> shift) & 0xff) as f32 / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn hex(color: u32) -> String {
    format!("#{color:06x}")
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::theme::{Theme, ThemeColor};
    use std::rc::Rc;

    use super::*;

    fn applied(palette: &TerminalPalette) -> ThemeColor {
        let mut theme = Theme::default();
        theme.apply_config(&Rc::new(theme_config("Test", palette)));
        theme.colors
    }

    #[test]
    fn the_interface_shares_the_terminal_background_and_frames_it_darker() {
        let palette = TerminalPalette::default();
        let colors = applied(&palette);
        let same = |interface, terminal| rgb_value(interface) == rgb_value(terminal);
        assert!(same(colors.background, palette.background));
        assert_eq!(rgb_value(colors.sidebar), mix(0x0d1117, 0, 0.32));
        assert!(same(colors.title_bar, colors.sidebar));
        assert!(
            same(colors.primary, palette.normal[4]),
            "the accent is the scheme's blue"
        );
        assert!(
            same(colors.danger, palette.normal[1]),
            "states take the scheme's red"
        );
        assert!(same(colors.success, palette.normal[2]));
        assert!(same(colors.warning, palette.normal[3]));
        assert!(
            same(colors.selection, colors.primary),
            "the interface selects in the accent, not the terminal's selection"
        );
        assert!(
            (colors.selection.a - 0.3).abs() < 0.01,
            "the text shows through"
        );
    }

    #[test]
    fn a_dark_schemes_unreadable_blue_is_lifted_into_sight() {
        let palette = crate::color_scheme::palette("Builtin Dark").unwrap();
        let colors = applied(&palette);
        let accent = rgb_value(colors.primary);
        assert!(contrast(0x0d0dc8, 0x000000) < 3.);
        // Within rounding to eight-bit channels.
        assert!(
            oklab(accent)[0] >= DARK_STATE_LIGHTNESS.0 - 0.005,
            "{accent:06x}"
        );
        assert!(contrast(accent, 0x000000) >= MINIMUM_CONTRAST);
        let hue = |[_, a, b]: [f64; 3]| b.atan2(a).to_degrees();
        assert!((hue(oklab(accent)) - hue(oklab(0x0d0dc8))).abs() < 1.);
    }

    #[test]
    fn a_light_scheme_gives_a_light_interface_with_bars_of_its_background() {
        let palette = crate::color_scheme::palette("GitHub Light Default").unwrap();
        assert!(is_light(&palette));
        let config = theme_config("Test", &palette);
        assert!(!config.mode.is_dark());
        let colors = applied(&palette);
        assert_eq!(rgb_value(colors.sidebar), 0xffffff);
        assert_eq!(rgb_value(colors.title_bar), 0xffffff);
    }

    #[test]
    fn a_dialog_stands_off_the_window_it_dims_and_its_buttons_off_the_dialog() {
        let dark = applied(&TerminalPalette::default());
        let light = applied(&crate::color_scheme::palette("GitHub Light Default").unwrap());
        let lum = |color| luminance(rgb_value(color));
        assert!(lum(dark.background) < lum(dark.popover));
        assert!(
            lum(dark.popover) < lum(dark.secondary),
            "a secondary button shows inside a dialog"
        );
        assert!(lum(light.secondary) < lum(light.popover));
        assert!(dark.overlay.a > 0.5 && light.overlay.a > 0.25);
        for colors in [dark, light] {
            let switch = contrast(rgb_value(colors.switch), rgb_value(colors.popover));
            assert!(
                switch > 1.3,
                "one that is off shows in a menu: {switch:.2}:1"
            );
        }
    }

    #[test]
    fn a_light_schemes_brown_yellow_comes_back_amber_and_its_red_stays() {
        let palette = crate::color_scheme::palette("GitHub Light Default").unwrap();
        let colors = applied(&palette);
        let hue = |[_, a, b]: [f64; 3]| b.atan2(a).to_degrees();
        let brown = oklab(0x4d2d00);
        let warning = oklab(rgb_value(colors.warning));
        let (low, high) = LIGHT_STATE_LIGHTNESS;
        assert!((low..=high).contains(&warning[0]), "{warning:?}");
        assert!((hue(warning) - hue(brown)).abs() < 1., "the hue is kept");
        assert!(contrast(rgb_value(colors.warning), 0xffffff) >= MINIMUM_CONTRAST);
        assert_eq!(rgb_value(colors.danger), 0xcf222e, "in range, left alone");
    }

    #[test]
    fn oklab_round_trips() {
        for color in [0x000000, 0xffffff, 0x4d2d00, 0x0969da, 0x3fb950] {
            assert_eq!(from_oklab(oklab(color)), Some(color));
        }
    }

    #[test]
    fn text_stays_legible_on_every_surface_of_every_built_in_scheme() {
        for name in crate::color_scheme::names() {
            let palette = crate::color_scheme::palette(name).unwrap();
            let colors = applied(&palette);
            for surface in [colors.background, colors.sidebar, colors.popover] {
                for (role, text) in [
                    ("foreground", colors.foreground),
                    ("muted", colors.muted_foreground),
                ] {
                    let ratio = contrast(rgb_value(text), rgb_value(surface));
                    assert!(
                        ratio >= MINIMUM_CONTRAST,
                        "{name}: {role} text has {ratio:.2}:1"
                    );
                }
            }
        }
    }

    #[test]
    fn legible_leaves_readable_text_alone_and_pushes_faint_text_out() {
        assert_eq!(legible(0xeeeeef, &[0x111111], false), 0xeeeeef);
        let faint = legible(0x333333, &[0x111111], false);
        assert!(contrast(faint, 0x111111) >= MINIMUM_CONTRAST);
        // Out of reach even in white: white is the best there is.
        assert_eq!(legible(0x999999, &[0x777777], false), 0xffffff);
    }
}
