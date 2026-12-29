//! The interface's font and the one of terminals and code (ADR 0116): their defaults, the
//! system's and a bundled one (ADR 0101), and the families installed on this machine, short
//! of those GPUI's Linux rasterizer cannot draw.

use gpui_kit::{App, Global, SharedString, TextSystem, font};
use std::borrow::Cow;

/// The default font of terminals and code, bundled so a Pane's columns do not depend on what
/// the machine has installed. Its four faces are what the terminal draws: bold and italic
/// each, and both.
pub(crate) const DEFAULT_FAMILY: &str = "JetBrains Mono NL";
/// GPUI's name for the system's own font, the interface's default.
pub(crate) const SYSTEM_FAMILY: &str = ".SystemUIFont";

/// What a font is for (ADR 0116).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FontUse {
    /// Words: the interface, what a Chat says and rendered Markdown.
    Interface,
    /// Terminals, and code and commands in a block of their own.
    Code,
}

impl FontUse {
    pub(crate) const ALL: [Self; 2] = [Self::Interface, Self::Code];

    /// The family it draws with unless another is chosen. The system's is named as Kit's
    /// theme names it, by the family it resolves to: on Linux the virtual name is looked up
    /// anew for every run of text.
    fn default_family(self, cx: &App) -> SharedString {
        match self {
            Self::Code => SharedString::new_static(DEFAULT_FAMILY),
            Self::Interface => {
                let text_system = cx.text_system();
                text_system
                    .get_font_for_id(text_system.resolve_font(&font(SYSTEM_FAMILY)))
                    .map_or(SharedString::new_static(SYSTEM_FAMILY), |font| font.family)
            }
        }
    }
}

/// One `T` for each [`FontUse`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ByUse<T> {
    pub(crate) interface: T,
    pub(crate) code: T,
}

impl<T> std::ops::Index<FontUse> for ByUse<T> {
    type Output = T;

    fn index(&self, font_use: FontUse) -> &T {
        match font_use {
            FontUse::Interface => &self.interface,
            FontUse::Code => &self.code,
        }
    }
}

impl<T> std::ops::IndexMut<FontUse> for ByUse<T> {
    fn index_mut(&mut self, font_use: FontUse) -> &mut T {
        match font_use {
            FontUse::Interface => &mut self.interface,
            FontUse::Code => &mut self.code,
        }
    }
}

/// Marks an App whose text system has the bundled fonts.
struct BundledFonts;

impl Global for BundledFonts {}

/// Adds the bundled fonts to `cx`'s text system, once per App, before any text names them.
pub(crate) fn load(cx: &mut App) {
    if cx.has_global::<BundledFonts>() {
        return;
    }
    cx.text_system()
        .add_fonts(vec![
            Cow::Borrowed(include_bytes!(
                "../assets/fonts/JetBrainsMonoNL-Regular.ttf"
            )),
            Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMonoNL-Bold.ttf")),
            Cow::Borrowed(include_bytes!("../assets/fonts/JetBrainsMonoNL-Italic.ttf")),
            Cow::Borrowed(include_bytes!(
                "../assets/fonts/JetBrainsMonoNL-BoldItalic.ttf"
            )),
        ])
        .expect("the bundled fonts are valid font files");
    cx.set_global(BundledFonts);
}

/// Why a chosen family is drawn with the default instead.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Substitution {
    NotInstalled,
    /// GPUI's Linux rasterizer would panic on one of its glyphs.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Undrawable,
}

/// The family `chosen` for `font_use` is drawn with, an empty name being the default, and
/// why that is not `chosen` when it is not. A missing family would otherwise draw in GPUI's
/// fallback, a proportional font that breaks a terminal's grid.
pub(crate) fn drawn(
    font_use: FontUse,
    chosen: &SharedString,
    cx: &App,
) -> (SharedString, Option<Substitution>) {
    if chosen == DEFAULT_FAMILY {
        return (chosen.clone(), None);
    }
    let default = font_use.default_family(cx);
    if chosen.is_empty() {
        return (default, None);
    }
    if !is_installed(chosen, cx) {
        return (default, Some(Substitution::NotInstalled));
    }
    #[cfg(target_os = "linux")]
    match linux::UNDRAWABLE.get() {
        // Until the scan answers; `Condr` applies the font again when it does.
        None => return (default, None),
        Some(undrawable) if undrawable.contains(chosen.as_ref()) => {
            return (default, Some(Substitution::Undrawable));
        }
        Some(_) => {}
    }
    (chosen.clone(), None)
}

/// Whether `family` is installed, asked as Kit asks it for its own default: a family that
/// is not resolves to the same fallback as one that cannot exist. One lookup, where listing
/// every font costs a tenth of a second. Wrong only for the first family of GPUI's fallback
/// stack (Helvetica on macOS), which is proportional anyway.
fn is_installed(family: &str, cx: &App) -> bool {
    let text_system = cx.text_system();
    text_system.resolve_font(&font(family))
        != text_system.resolve_font(&font("condr-font-that-is-not-installed"))
}

/// The families the Font dropdowns offer: every installed one but macOS's hidden ones,
/// alphabetically, short of those Linux cannot draw. Slow, so it runs off the UI thread.
pub(crate) fn families(text_system: &TextSystem) -> Vec<SharedString> {
    let mut names = text_system.all_font_names();
    names.retain(|name| !name.starts_with('.'));
    #[cfg(target_os = "linux")]
    {
        let undrawable = linux::undrawable();
        names.retain(|name| !undrawable.contains(name));
    }
    names.sort_by_cached_key(|name| name.to_lowercase());
    names.dedup();
    names.into_iter().map(SharedString::from).collect()
}

#[cfg(target_os = "linux")]
pub(crate) mod linux {
    use std::collections::HashSet;
    use std::sync::OnceLock;

    pub(super) static UNDRAWABLE: OnceLock<HashSet<String>> = OnceLock::new();

    /// The installed families with a face swash cannot draw, read once per process from
    /// the system fonts GPUI's Linux text system reads, by the first family name of each
    /// face as GPUI names them. Slow, so it runs off the UI thread.
    pub(crate) fn undrawable() -> &'static HashSet<String> {
        UNDRAWABLE.get_or_init(|| {
            let mut fonts = fontdb::Database::new();
            fonts.load_system_fonts();
            let undrawable: HashSet<String> = fonts
                .faces()
                .filter(|face| {
                    fonts
                        .with_face_data(face.id, super::has_undrawable_bitmap)
                        .unwrap_or(false)
                })
                .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
                .collect();
            for family in &undrawable {
                tracing::warn!(
                    "the font {family:?} has bitmap glyphs Linux cannot draw (dfrg/swash#139), \
                     so the default font is used in its place"
                );
            }
            undrawable
        })
    }
}

/// Whether swash 0.2 would panic drawing some glyph of face `index` in `data`, as GPUI on
/// Linux draws an embedded bitmap at its exact size: an EBDT mask whose rows are padded to
/// a byte (image formats 1 and 6), at 1, 2 or 4 bits a pixel, zero pixels wide. swash
/// splits the mask into rows of that many bytes (dfrg/swash#139). Anonymous Pro stores its
/// space so at 10 to 13 ppem.
/// shortcut: GPUI's swash panics on these glyphs; drop this and its scan once a swash with
/// dfrg/swash#145 or #140 reaches GPUI.
#[cfg(any(target_os = "linux", test))]
fn has_undrawable_bitmap(data: &[u8], index: u32) -> bool {
    use skrifa::bitmap::{BitmapData, BitmapFormat, BitmapStrikes, MaskData};
    use skrifa::raw::TableProvider as _;
    use skrifa::{FontRef, GlyphId};

    let Ok(font) = FontRef::from_index(data, index) else {
        return false;
    };
    let Some(strikes) = BitmapStrikes::with_format(&font, BitmapFormat::Ebdt) else {
        return false;
    };
    let glyphs = font.maxp().map_or(0, |maxp| maxp.num_glyphs());
    strikes.iter().any(|strike| {
        (0..glyphs).any(|glyph| {
            strike.get(GlyphId::from(glyph)).is_some_and(|bitmap| {
                bitmap.width == 0
                    && matches!(
                        bitmap.data,
                        BitmapData::Mask(MaskData {
                            is_packed: false,
                            bpp: 1 | 2 | 4,
                            ..
                        })
                    )
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::has_undrawable_bitmap;

    /// A font of one glyph with only `maxp` and a 10 ppem EBLC/EBDT strike, the glyph one
    /// row of `width` pixels at `bit_depth` in EBDT image format `image_format` (1 pads
    /// each row to a byte, 2 packs them), its metrics small.
    fn strike_font(image_format: u16, bit_depth: u8, width: u8) -> Vec<u8> {
        let row = (usize::from(width) * usize::from(bit_depth)).div_ceil(8);
        // Small glyph metrics: height, width, bearing x, bearing y, advance.
        let mut glyph = vec![1, width, 0, 1, width.max(1)];
        glyph.resize(glyph.len() + row, 0xff);
        let mut ebdt = vec![0, 2, 0, 0];
        ebdt.extend_from_slice(&glyph);

        let mut eblc = vec![0, 2, 0, 0];
        eblc.extend_from_slice(&1u32.to_be_bytes());
        // The one BitmapSize: its subtable list right after it, at 56, 24 bytes long.
        for field in [56u32, 24, 1, 0] {
            eblc.extend_from_slice(&field.to_be_bytes());
        }
        eblc.extend_from_slice(&[0; 24]);
        eblc.extend_from_slice(&[0, 0, 0, 0, 10, 10, bit_depth, 1]);
        // The list's one record, glyphs 0 to 0, and its index subtable 8 bytes on: format 1,
        // the image data just past EBDT's header, and the glyph's start and end.
        eblc.extend_from_slice(&[0, 0, 0, 0]);
        eblc.extend_from_slice(&8u32.to_be_bytes());
        eblc.extend_from_slice(&1u16.to_be_bytes());
        eblc.extend_from_slice(&image_format.to_be_bytes());
        for field in [4u32, 0, glyph.len() as u32] {
            eblc.extend_from_slice(&field.to_be_bytes());
        }

        let maxp = vec![0, 0, 0x50, 0, 0, 1];
        sfnt(&[(*b"EBDT", ebdt), (*b"EBLC", eblc), (*b"maxp", maxp)])
    }

    /// An OpenType file holding `tables`, which must come sorted by tag.
    fn sfnt(tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut file = vec![0, 1, 0, 0];
        file.extend_from_slice(&(tables.len() as u16).to_be_bytes());
        file.extend_from_slice(&[0; 6]);
        let mut data = Vec::new();
        let start = 12 + 16 * tables.len();
        for (tag, table) in tables {
            file.extend_from_slice(tag);
            file.extend_from_slice(&0u32.to_be_bytes());
            file.extend_from_slice(&((start + data.len()) as u32).to_be_bytes());
            file.extend_from_slice(&(table.len() as u32).to_be_bytes());
            data.extend_from_slice(table);
            data.resize(data.len().next_multiple_of(4), 0);
        }
        file.extend(data);
        file
    }

    #[test]
    fn a_zero_width_byte_aligned_mask_is_undrawable() {
        for bit_depth in [1, 2, 4] {
            assert!(
                has_undrawable_bitmap(&strike_font(1, bit_depth, 0), 0),
                "{bit_depth} bits"
            );
        }
    }

    #[test]
    fn other_bitmaps_and_outline_fonts_are_drawable() {
        // Wider glyphs, packed rows and 8-bit masks decode without dividing rows by width.
        assert!(!has_undrawable_bitmap(&strike_font(1, 1, 3), 0));
        assert!(!has_undrawable_bitmap(&strike_font(2, 1, 0), 0));
        assert!(!has_undrawable_bitmap(&strike_font(1, 8, 0), 0));
        assert!(!has_undrawable_bitmap(
            include_bytes!("../assets/fonts/JetBrainsMonoNL-Regular.ttf"),
            0
        ));
        assert!(!has_undrawable_bitmap(b"not a font", 0));
    }
}
