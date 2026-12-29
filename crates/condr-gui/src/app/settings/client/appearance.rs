use super::*;
use crate::app::syntax::{self, CodeTheme};
use crate::fonts::{DEFAULT_FAMILY, SYSTEM_FAMILY, Substitution};
use crate::interface_colors;
use gpui_kit::component::select::SelectItem;
use rust_i18n::t;
use std::borrow::Cow;
use std::rc::Rc;

/// How long after the last font change the config file is written, so a run of
/// stepper clicks rewrites it once.
pub(in crate::app) const FONT_SAVE_DEBOUNCE: Duration = Duration::from_millis(300);

/// The GUI appearance preference. `System` follows the OS; the other two pin a mode.
/// Dark is the default: terminals are mostly kept dark, whatever the OS shows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::app) enum Appearance {
    System,
    Light,
    #[default]
    Dark,
}

impl Appearance {
    pub(in crate::app) const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::System];

    pub(in crate::app) fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub(in crate::app) fn label(self) -> Cow<'static, str> {
        match self {
            Self::System => t!("settings.appearance.system"),
            Self::Light => t!("settings.appearance.light"),
            Self::Dark => t!("settings.appearance.dark"),
        }
    }

    /// Unrecognized values take the default rather than failing to load.
    pub(in crate::app) fn from_str(value: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|appearance| appearance.as_str() == value)
            .unwrap_or_default()
    }
}

/// The interface's font and the one of terminals and code, as the Appearance page sets
/// them (ADR 0116).
pub(in crate::app) type Fonts = ByUse<FontSetting>;

#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct FontSetting {
    /// As chosen, empty for the default; `crate::fonts::drawn` says what it draws as
    /// (ADR 0101).
    pub family: SharedString,
    pub size: f32,
}

impl FontSetting {
    pub(in crate::app) const MAX_SIZE: f32 = 24.;
    pub(in crate::app) const DEFAULT_SIZE: f32 = 14.;

    /// What the theme and the config file get: a blank family is the default and the size
    /// is clamped. The typed value itself stays as is.
    pub(in crate::app) fn normalized(&self, font_use: FontUse) -> Self {
        Self {
            family: if self.family.trim().is_empty() {
                SharedString::default()
            } else {
                self.family.clone()
            },
            size: font_use.clamp_size(self.size),
        }
    }
}

impl Default for FontSetting {
    fn default() -> Self {
        Self {
            family: SharedString::default(),
            size: Self::DEFAULT_SIZE,
        }
    }
}

impl FontUse {
    /// The interface stays large enough to find the way back to this page.
    pub(in crate::app) fn min_size(self) -> f32 {
        match self {
            Self::Interface => 10.,
            Self::Code => 6.,
        }
    }

    /// Whole pixels within bounds: the stepper moves by one and shows integers, so a
    /// hand-edited `13.5` becomes 14 rather than a value the UI cannot display.
    pub(in crate::app) fn clamp_size(self, size: f32) -> f32 {
        if size.is_finite() {
            size.round().clamp(self.min_size(), FontSetting::MAX_SIZE)
        } else {
            FontSetting::DEFAULT_SIZE
        }
    }

    /// What its family's row and field are known by.
    fn family_id(self) -> &'static str {
        match self {
            Self::Interface => "interface-font-family",
            Self::Code => "code-font-family",
        }
    }

    /// What its size's row and stepper are known by.
    fn size_id(self) -> &'static str {
        match self {
            Self::Interface => "interface-font-size",
            Self::Code => "code-font-size",
        }
    }
}

/// Everything reads the fonts from the theme, which a mode change leaves them in. A family
/// that cannot be drawn gives the default its place (ADR 0101).
pub(in crate::app) fn apply_fonts(fonts: &Fonts, cx: &mut App) {
    let (interface, _) = crate::fonts::drawn(FontUse::Interface, &fonts.interface.family, cx);
    let (code, _) = crate::fonts::drawn(FontUse::Code, &fonts.code.family, cx);
    let theme = Theme::global_mut(cx);
    theme.font_family = interface;
    // The theme's is the rem. The size chosen is the one most text has, `text_sm`'s.
    theme.font_size = px(fonts.interface.size / 0.875);
    theme.mono_font_family = code;
    theme.mono_font_size = px(fonts.code.size);
    // The Base layer keeps its own projection of the typography tokens.
    Theme::sync_base(cx);
    cx.refresh_windows();
}

/// What a light interface shows when no light scheme is chosen: the light half of the
/// built-in default.
const DEFAULT_LIGHT_COLOR_SCHEME: &str = "GitHub Light Default";

/// The terminal colour schemes for each mode. The interface shows the one for its mode
/// and takes its own colours from it (ADR 0062).
pub(in crate::app) struct ColorSchemes {
    dark: TerminalPalette,
    light: TerminalPalette,
}

impl Global for ColorSchemes {}

/// Installs the interface themes derived from the `dark` and `light` schemes, then shows
/// the pair's half for the current mode. Names come from the built-in collection; an
/// empty or unknown name, or one of the other lightness, selects that half's default.
pub(in crate::app) fn apply_color_schemes(dark: &str, light: &str, cx: &mut App) {
    let dark = crate::color_scheme::palette(dark)
        .filter(|palette| !interface_colors::is_light(palette))
        .unwrap_or_default();
    let light = crate::color_scheme::palette(light)
        .filter(interface_colors::is_light)
        .or_else(|| crate::color_scheme::palette(DEFAULT_LIGHT_COLOR_SCHEME))
        .expect("the default light scheme is built in");
    let theme = Theme::global_mut(cx);
    theme.dark_theme = Rc::new(interface_colors::theme_config("Condr Dark", &dark));
    theme.light_theme = Rc::new(interface_colors::theme_config("Condr Light", &light));
    cx.set_global(ColorSchemes { dark, light });
    // Reloading the mode puts the new pair's colours over the old ones.
    Theme::change(cx.theme().mode, None, cx);
    sync_terminal_palette(cx);
    syntax::apply_code_theme(cx);
}

/// Points the terminals at the scheme for the mode the interface now shows.
fn sync_terminal_palette(cx: &mut App) {
    let Some(schemes) = cx.try_global::<ColorSchemes>() else {
        return;
    };
    let palette = if cx.theme().is_dark() {
        schemes.dark.clone()
    } else {
        schemes.light.clone()
    };
    cx.set_global(palette);
    cx.refresh_windows();
}

/// Applies a chosen Appearance: the native window-chrome override plus the theme.
///
/// Forcing an appearance stops the platform from tracking system light/dark changes,
/// so `System` clears the override instead of setting one. A system appearance change
/// goes through [`sync_theme_with_system`], which leaves the override alone.
pub(in crate::app) fn apply_appearance(
    appearance: Appearance,
    window: Option<&mut Window>,
    cx: &mut App,
) {
    match appearance {
        Appearance::System => {
            cx.set_window_appearance(None);
            Theme::sync_system_appearance(window, cx);
        }
        Appearance::Light => {
            cx.set_window_appearance(Some(WindowAppearance::Light));
            Theme::change(ThemeMode::Light, window, cx);
        }
        Appearance::Dark => {
            cx.set_window_appearance(Some(WindowAppearance::Dark));
            Theme::change(ThemeMode::Dark, window, cx);
        }
    }
    sync_terminal_palette(cx);
    syntax::apply_code_theme(cx);
}

/// Re-resolves `System` after the operating system changed its appearance.
pub(in crate::app) fn sync_theme_with_system(window: &mut Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
    sync_terminal_palette(cx);
    syntax::apply_code_theme(cx);
}

/// The Colors entry standing for the built-in palette, stored as an empty name.
pub(in crate::app) fn default_color_scheme_label() -> SharedString {
    t!("settings.appearance.default_scheme").into()
}

pub(in crate::app) fn color_scheme_name(label: &SharedString) -> SharedString {
    // A list made before the language changed still says Default in the old one.
    let default = crate::i18n::LANGUAGES.iter().any(|(locale, _)| {
        label.as_ref() == t!("settings.appearance.default_scheme", locale = locale)
    });
    if default {
        SharedString::default()
    } else {
        label.clone()
    }
}

pub(in crate::app) type ColorSchemeSelect = SelectState<SearchableVec<SharedString>>;

/// What the Mode dropdown shows. Its getter only ever sees an `&App`.
// The field callbacks below are named so tests can drive them the way the widgets
// do; the widgets themselves belong to GPUI Kit and expose no test hooks.
pub(in crate::app) fn selected_appearance(owner: &WeakEntity<Condr>, cx: &App) -> SharedString {
    owner
        .upgrade()
        .map(|owner| owner.read(cx).appearance)
        .unwrap_or_default()
        .as_str()
        .into()
}

/// The Language dropdown's entry for following the system, `[client] language` unset.
const SYSTEM_LANGUAGE: &str = "system";

/// What the Language dropdown shows. Its getter only ever sees an `&App`.
pub(in crate::app) fn selected_language(owner: &WeakEntity<Condr>, cx: &App) -> SharedString {
    owner
        .upgrade()
        .and_then(|owner| owner.read(cx).language.clone())
        .unwrap_or_else(|| SYSTEM_LANGUAGE.to_owned())
        .into()
}

/// What the Language dropdown does.
pub(in crate::app) fn select_language(owner: &WeakEntity<Condr>, value: &str, cx: &mut App) {
    let language = (value != SYSTEM_LANGUAGE).then(|| value.to_owned());
    let _ = owner.update(cx, |this, cx| this.set_language(language, cx));
}

/// What the Mode dropdown does. Its setter only ever sees an `&mut App`.
pub(in crate::app) fn select_appearance(owner: &WeakEntity<Condr>, value: &str, cx: &mut App) {
    let appearance = Appearance::from_str(value);
    let _ = owner.update(cx, |this, cx| this.set_appearance(appearance, cx));
}

/// What `font_use`'s Font dropdown shows, empty for Default; tests read it without the
/// widget.
#[cfg(all(test, feature = "test-support"))]
pub(in crate::app) fn font_family(
    settings: &Entity<SettingsView>,
    font_use: FontUse,
    cx: &App,
) -> Option<SharedString> {
    settings.read(cx).font_families[font_use]
        .read(cx)
        .selected_value()
        .cloned()
}

/// What picking a family in `font_use`'s Font dropdown does; tests call it without the
/// widget.
#[cfg(all(test, feature = "test-support"))]
pub(in crate::app) fn select_font_family(
    settings: &Entity<SettingsView>,
    font_use: FontUse,
    family: SharedString,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| this.choose_font(font_use, family, cx));
}

/// Whether `font_use`'s family is not the default, so its reset button shows.
pub(in crate::app) fn font_family_is_dirty(
    owner: &WeakEntity<Condr>,
    font_use: FontUse,
    cx: &App,
) -> bool {
    owner
        .upgrade()
        .is_some_and(|owner| !owner.read(cx).fonts[font_use].family.is_empty())
}

/// What a Font reset button does: back to Default, in the preference and the dropdown.
pub(in crate::app) fn reset_font_family(
    settings: &Entity<SettingsView>,
    font_use: FontUse,
    window: &mut Window,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| {
        this.choose_font(font_use, SharedString::default(), cx);
        this.font_families[font_use].update(cx, |select, cx| {
            select.set_selected_value(&SharedString::default(), window, cx)
        });
    });
}

/// One entry of a Font dropdown: a family, or the default as an empty one. Each shows in
/// its own font, as herdr's does, unless it would not draw as itself.
#[derive(Clone)]
pub(in crate::app) struct FontChoice {
    font_use: FontUse,
    family: SharedString,
    preview: bool,
}

impl FontChoice {
    fn shown(&self) -> AnyElement {
        let family = match self.font_use {
            _ if !self.family.is_empty() => self.family.clone(),
            FontUse::Interface => SharedString::new_static(SYSTEM_FAMILY),
            FontUse::Code => SharedString::new_static(DEFAULT_FAMILY),
        };
        div()
            .when(self.preview, |this| this.font_family(family))
            .child(self.title())
            .into_any_element()
    }
}

impl SelectItem for FontChoice {
    type Value = SharedString;

    fn title(&self) -> SharedString {
        match self.font_use {
            _ if !self.family.is_empty() => self.family.clone(),
            FontUse::Interface => t!("settings.appearance.system_font").into(),
            FontUse::Code => t!("settings.appearance.default_font", family = DEFAULT_FAMILY).into(),
        }
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(self.shown())
    }

    fn render(&self, _: &mut Window, _: &mut App) -> impl IntoElement {
        self.shown()
    }

    fn value(&self) -> &SharedString {
        &self.family
    }
}

pub(in crate::app) type FontSelect = SelectState<SearchableVec<FontChoice>>;

/// `font_use`'s Font dropdown's entries: Default, then `families`, then `chosen` where they lack it,
/// as they do a family that is not installed.
pub(in crate::app) fn font_choices(
    font_use: FontUse,
    families: Vec<SharedString>,
    chosen: &SharedString,
    cx: &App,
) -> SearchableVec<FontChoice> {
    let mut choices: Vec<FontChoice> = std::iter::once(SharedString::default())
        .chain(families)
        .map(|family| FontChoice {
            font_use,
            family,
            preview: true,
        })
        .collect();
    if !choices.iter().any(|choice| choice.family == *chosen) {
        choices.push(FontChoice {
            font_use,
            family: chosen.clone(),
            preview: crate::fonts::drawn(font_use, chosen, cx).0 == *chosen,
        });
    }
    SearchableVec::new(choices)
}

/// One font's group: its family and its size.
fn font_group(
    font_use: FontUse,
    owner: &WeakEntity<Condr>,
    settings: &Entity<SettingsView>,
    select: &Entity<FontSelect>,
    cx: &App,
) -> SettingsGroup {
    let title = match font_use {
        FontUse::Interface => message!("settings.appearance.interface_font"),
        FontUse::Code => message!("settings.appearance.code_font"),
    };
    SettingsGroup::new()
        .title(title)
        .item(font_family_item(font_use, owner, settings, select, cx))
        .item(font_size_row(font_use, settings))
}

/// A Font row: the dropdown, its reset, and under it why another font is drawn than the one
/// chosen, when it is (ADR 0101).
fn font_family_item(
    font_use: FontUse,
    owner: &WeakEntity<Condr>,
    settings: &Entity<SettingsView>,
    select: &Entity<FontSelect>,
    cx: &App,
) -> SettingRow {
    let chosen = owner
        .upgrade()
        .map(|owner| owner.read(cx).fonts[font_use].family.clone())
        .unwrap_or_default();
    let substitution = crate::fonts::drawn(font_use, &chosen, cx).1;
    let description = match (font_use, substitution) {
        (FontUse::Interface, None) => message!("settings.appearance.interface_font_description"),
        (FontUse::Interface, Some(Substitution::NotInstalled)) => message!(
            "settings.appearance.interface_font_not_installed",
            family = chosen
        ),
        (FontUse::Interface, Some(Substitution::Undrawable)) => message!(
            "settings.appearance.interface_font_undrawable",
            family = chosen
        ),
        (FontUse::Code, None) => message!("settings.appearance.code_font_description"),
        (FontUse::Code, Some(Substitution::NotInstalled)) => message!(
            "settings.appearance.code_font_not_installed",
            family = chosen,
            default = DEFAULT_FAMILY
        ),
        (FontUse::Code, Some(Substitution::Undrawable)) => message!(
            "settings.appearance.code_font_undrawable",
            family = chosen,
            default = DEFAULT_FAMILY
        ),
    };
    let select = select.clone();
    let dirty_owner = owner.clone();
    let reset_settings = settings.clone();
    SettingRow::new(message!("settings.appearance.font"), move |_, _| {
        scheme_select_field(font_use.family_id(), &select)
    })
    .reset(
        font_use.family_id(),
        move |cx| font_family_is_dirty(&dirty_owner, font_use, cx),
        move |window, cx| reset_font_family(&reset_settings, font_use, window, cx),
    )
    .description(description)
}

/// What `font_use`'s Font size field shows.
pub(in crate::app) fn font_size(
    settings: &Entity<SettingsView>,
    font_use: FontUse,
    cx: &App,
) -> f64 {
    f64::from(settings.read(cx).font_drafts[font_use].size)
}

/// What `font_use`'s Font size field does on every change.
pub(in crate::app) fn select_font_size(
    settings: &Entity<SettingsView>,
    font_use: FontUse,
    size: f64,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| {
        this.font_drafts[font_use].size = size as f32;
        this.commit_font(font_use, cx);
    });
}

/// What the Font size stepper buttons do: one pixel at a time, within bounds.
pub(in crate::app) fn step_font_size(
    settings: &Entity<SettingsView>,
    font_use: FontUse,
    delta: f32,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| {
        let draft = &mut this.font_drafts[font_use];
        draft.size = font_use.clamp_size(draft.size + delta);
        this.commit_font(font_use, cx);
    });
}

/// Whether `mode`'s colors are not their default, so their reset button shows.
pub(in crate::app) fn color_scheme_is_dirty(
    owner: &WeakEntity<Condr>,
    mode: ThemeMode,
    cx: &App,
) -> bool {
    owner
        .upgrade()
        .is_some_and(|owner| !owner.read(cx).color_scheme(mode).is_empty())
}

/// What `mode`'s colors' reset button does: back to its default, in both the preference
/// and the select widget.
pub(in crate::app) fn reset_color_scheme(
    owner: &WeakEntity<Condr>,
    mode: ThemeMode,
    select: &Entity<ColorSchemeSelect>,
    window: &mut Window,
    cx: &mut App,
) {
    let _ = owner.update(cx, |this, cx| {
        this.set_color_scheme(mode, SharedString::default(), cx)
    });
    select.update(cx, |select, cx| {
        select.set_selected_value(&default_color_scheme_label(), window, cx);
    });
}

/// This Client's appearance and terminal rendering preferences.
pub(in crate::app) fn appearance_page(
    owner: &WeakEntity<Condr>,
    settings: &Entity<SettingsView>,
    font_families: &ByUse<Entity<FontSelect>>,
    dark_color_scheme: &Entity<ColorSchemeSelect>,
    light_color_scheme: &Entity<ColorSchemeSelect>,
    code_theme: &Entity<ColorSchemeSelect>,
    cx: &App,
) -> SettingsPage {
    let selected_owner = owner.clone();
    let select_owner = owner.clone();
    let options = Appearance::ALL
        .map(|appearance| (appearance.as_str().into(), appearance.label().into()))
        .to_vec();
    SettingsPage::new(t!("settings.appearance.title"))
        .group(SettingsGroup::new().item(
            language_row(owner).description(message!("settings.appearance.language_description")),
        ))
        .group(
            SettingsGroup::new().item(
                SettingRow::dropdown(
                    "appearance",
                    message!("settings.appearance.theme"),
                    options,
                    move |cx| selected_appearance(&selected_owner, cx),
                    move |value: SharedString, cx| select_appearance(&select_owner, &value, cx),
                    Some(Appearance::default().as_str()),
                )
                .description(message!("settings.appearance.theme_description")),
            ),
        )
        .group(font_group(
            FontUse::Interface,
            owner,
            settings,
            &font_families[FontUse::Interface],
            cx,
        ))
        .group(font_group(
            FontUse::Code,
            owner,
            settings,
            &font_families[FontUse::Code],
            cx,
        ))
        .group(
            SettingsGroup::new()
                .title(message!("settings.appearance.colors"))
                .item(color_scheme_item(owner, ThemeMode::Dark, dark_color_scheme))
                .item(color_scheme_item(
                    owner,
                    ThemeMode::Light,
                    light_color_scheme,
                ))
                .item(code_theme_item(owner, code_theme)),
        )
}

/// The interface's language, as Appearance and First-run setup show it.
pub(in crate::app) fn language_row(owner: &WeakEntity<Condr>) -> SettingRow {
    let (language_get, language_set) = (owner.clone(), owner.clone());
    let system = (SYSTEM_LANGUAGE, t!("settings.appearance.system").into());
    let own_names = crate::i18n::LANGUAGES.map(|(language, name)| (language, name.into()));
    let languages = std::iter::once(system)
        .chain(own_names)
        .map(|(language, name): (_, SharedString)| (language.into(), name))
        .collect();
    SettingRow::dropdown(
        "language",
        message!("settings.appearance.language"),
        languages,
        move |cx| selected_language(&language_get, cx),
        move |value: SharedString, cx| select_language(&language_set, &value, cx),
        Some(SYSTEM_LANGUAGE),
    )
}

/// `font_use`'s size, as Appearance and First-run setup show it.
pub(in crate::app) fn font_size_row(
    font_use: FontUse,
    settings: &Entity<SettingsView>,
) -> SettingRow {
    let (size_get, size_set, size_dirty) = (settings.clone(), settings.clone(), settings.clone());
    let default_size = f64::from(FontSetting::DEFAULT_SIZE);
    SettingRow::new(message!("settings.appearance.font_size"), move |_, cx| {
        font_size_stepper(font_use, &size_get, cx)
    })
    .reset(
        font_use.size_id(),
        move |cx| font_size(&size_dirty, font_use, cx) != default_size,
        move |_, cx| select_font_size(&size_set, font_use, default_size, cx),
    )
    .description(match font_use {
        FontUse::Interface => message!("settings.appearance.interface_font_size_description"),
        FontUse::Code => message!("settings.appearance.code_font_size_description"),
    })
}

/// A stepper rather than a text field: the number widget rewrites half-typed values that
/// leave its range, and one pixel at a time is how a font size gets tuned anyway.
fn font_size_stepper(font_use: FontUse, settings: &Entity<SettingsView>, cx: &App) -> Div {
    let size = settings.read(cx).font_drafts[font_use].size;
    let id = font_use.size_id();
    let button = |direction: &'static str, icon, delta: f32, enabled: bool| {
        let settings = settings.clone();
        let label = if delta < 0. {
            t!("settings.appearance.decrease_font_size")
        } else {
            t!("settings.appearance.increase_font_size")
        };
        div()
            .debug_selector(move || format!("{id}-{direction}"))
            .child(
                Button::new(format!("{id}-{direction}"))
                    .icon(icon)
                    .small()
                    .outline()
                    .tooltip(label.clone())
                    .accessibility_label(label)
                    .disabled(!enabled)
                    .on_click(move |_, _, cx| step_font_size(&settings, font_use, delta, cx)),
            )
    };
    h_flex()
        .gap_2()
        .items_center()
        .child(button(
            "decrease",
            IconName::Minus,
            -1.,
            size > font_use.min_size(),
        ))
        .child(
            div()
                .min_w(rems(2.))
                .text_center()
                .child(format!("{size:.0}")),
        )
        .child(button(
            "increase",
            IconName::Plus,
            1.,
            size < FontSetting::MAX_SIZE,
        ))
}

impl Condr {
    pub(in crate::app) fn set_fps_monitor(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.fps_monitor == enabled {
            return;
        }
        self.fps_monitor = enabled;
        self.save_fps_monitor(cx);
        cx.notify();
        cx.refresh_windows();
    }

    pub(in crate::app) fn set_language(
        &mut self,
        language: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.language == language {
            return;
        }
        self.language = language;
        self.save_language(cx);
        gpui_kit::component::set_locale(crate::i18n::resolve(
            self.language.as_deref(),
            sys_locale::get_locales(),
        ));
        // The menus and the keymap's messages are worded when they are made; every
        // window's text is worded when it renders.
        self.apply_keymap(cx);
        cx.refresh_windows();
    }

    pub(in crate::app) fn set_appearance(
        &mut self,
        appearance: Appearance,
        cx: &mut Context<Self>,
    ) {
        if self.appearance == appearance {
            return;
        }
        self.appearance = appearance;
        self.save_appearance(cx);
        let handle = self.main_window();
        let owner = cx.weak_entity();
        // Resolving System reads the Window's own appearance, which Linux reports more
        // reliably than the app-global one. GPUI takes the Window out of its table for
        // the duration of an update, so it is unreachable from here — this runs inside
        // one — and the apply has to wait for the current update to finish. A closed
        // window has nothing left to theme. Applying refreshes the Window, which
        // repaints the dialog along with everything else, so there is nothing to notify.
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                apply_appearance(appearance, Some(window), cx)
            });
            // The other mode has its own scheme, which programs asking hear about.
            let _ = owner.update(cx, |this, cx| this.send_terminal_colors(None, cx));
            // Settings shows the new mode too.
            cx.refresh_windows();
        });
    }

    /// Stores the normalized font, so this value, the theme and the config file
    /// never disagree; the half-typed state lives in Settings. Saving is
    /// debounced so a burst of keystrokes rewrites the file once.
    pub(in crate::app) fn set_font(
        &mut self,
        font_use: FontUse,
        font: FontSetting,
        cx: &mut Context<Self>,
    ) {
        let font = font.normalized(font_use);
        if self.fonts[font_use] == font {
            return;
        }
        self.fonts[font_use] = font;
        apply_fonts(&self.fonts, cx);
        // The Chats measure their rows again.
        cx.notify();
        self._font_saves[font_use] = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FONT_SAVE_DEBOUNCE).await;
            // Notify so a save error reaches the UI without waiting for another event.
            let _ = this.update(cx, |this, cx| {
                this.save_font(font_use, cx);
                cx.notify();
            });
        }));
    }

    /// `mode`'s scheme, empty for its default.
    pub(in crate::app) fn color_scheme(&self, mode: ThemeMode) -> &SharedString {
        if mode.is_dark() {
            &self.dark_color_scheme
        } else {
            &self.light_color_scheme
        }
    }

    pub(in crate::app) fn set_color_scheme(
        &mut self,
        mode: ThemeMode,
        name: SharedString,
        cx: &mut Context<Self>,
    ) {
        if *self.color_scheme(mode) == name {
            return;
        }
        if mode.is_dark() {
            self.dark_color_scheme = name;
        } else {
            self.light_color_scheme = name;
        }
        self.save_color_scheme(mode, cx);
        apply_color_schemes(&self.dark_color_scheme, &self.light_color_scheme, cx);
        self.send_terminal_colors(None, cx);
    }

    /// Tells `key`'s Server, or every connected one, the colours terminals are drawn
    /// with, so a program asking for them hears what the user sees (ADR 0054).
    pub(in crate::app) fn send_terminal_colors(&self, key: Option<ConnectionKey>, cx: &App) {
        let palette = cx
            .try_global::<TerminalPalette>()
            .cloned()
            .unwrap_or_default();
        let colors = palette.colors();
        for connection in &self.connections {
            if key.is_none_or(|key| key == connection.key)
                && connection.status == ConnectionStatus::Connected
            {
                connection
                    .outbox
                    .send(ClientMessage::TerminalColors(colors));
            }
        }
    }

    /// An empty name is Default: GitHub Light in a light GUI, GitHub Dark in a dark one.
    pub(in crate::app) fn set_code_theme(&mut self, name: SharedString, cx: &mut Context<Self>) {
        if cx.global::<CodeTheme>().name == name {
            return;
        }
        syntax::set_code_theme(name, cx);
        self.save_code_theme(cx);
    }
}

/// One mode's terminal colour scheme, which the whole interface takes its colours from
/// while that mode shows (ADR 0062).
fn color_scheme_item(
    owner: &WeakEntity<Condr>,
    mode: ThemeMode,
    select: &Entity<ColorSchemeSelect>,
) -> SettingRow {
    let description = if mode.is_dark() {
        message!("settings.appearance.dark_colors_description")
    } else {
        message!("settings.appearance.light_colors_description")
    };
    color_scheme_row(owner, mode, select).description(description)
}

/// `mode`'s terminal colors, as Appearance and First-run setup show them.
pub(in crate::app) fn color_scheme_row(
    owner: &WeakEntity<Condr>,
    mode: ThemeMode,
    select: &Entity<ColorSchemeSelect>,
) -> SettingRow {
    let shown = select.clone();
    let reset_select = select.clone();
    let dirty_owner = owner.clone();
    let reset_owner = owner.clone();
    let (label, selector) = if mode.is_dark() {
        (
            message!("settings.appearance.dark_colors"),
            "dark-color-scheme",
        )
    } else {
        (
            message!("settings.appearance.light_colors"),
            "light-color-scheme",
        )
    };
    SettingRow::new(label, move |_, _| scheme_select_field(selector, &shown)).reset(
        selector,
        move |cx| color_scheme_is_dirty(&dirty_owner, mode, cx),
        move |window, cx| reset_color_scheme(&reset_owner, mode, &reset_select, window, cx),
    )
}

/// A searchable Select, as a scheme list needs filtering, which opens scrolled to the
/// current choice.
fn scheme_select_field<T: SelectItem + 'static>(
    selector: &'static str,
    select: &Entity<SelectState<SearchableVec<T>>>,
) -> Div
where
    T::Value: PartialEq + Clone,
{
    // The field slot shrinks to content, so the trigger and the menu need a width that
    // fits the longest scheme name. Rems, like the window itself; the window's minimum
    // width leaves room for this beside the page sidebar.
    div().debug_selector(move || selector.into()).child(
        Select::new(select)
            .w(rems(17.5))
            .menu_width(rems(20.))
            .menu_max_h(rems(22.5)),
    )
}

/// The code themes. Default, stored as an empty name, is GitHub Light in a light GUI and
/// GitHub Dark in a dark one; a named theme holds in both.
fn code_theme_item(owner: &WeakEntity<Condr>, select: &Entity<ColorSchemeSelect>) -> SettingRow {
    let shown = select.clone();
    let reset_select = select.clone();
    let reset_owner = owner.clone();
    SettingRow::new(
        message!("settings.appearance.highlight_theme"),
        move |_, _| scheme_select_field("code-theme", &shown),
    )
    .reset("code-theme", code_theme_is_dirty, move |window, cx| {
        reset_code_theme(&reset_owner, &reset_select, window, cx)
    })
    .description(message!("settings.appearance.highlight_theme_description"))
}

/// Whether the code theme is not Default, so its reset button shows.
pub(in crate::app) fn code_theme_is_dirty(cx: &App) -> bool {
    !selected_code_theme(cx).is_empty()
}

/// What the code theme's reset button does: back to Default, in both the preference and
/// the Select.
pub(in crate::app) fn reset_code_theme(
    owner: &WeakEntity<Condr>,
    select: &Entity<ColorSchemeSelect>,
    window: &mut Window,
    cx: &mut App,
) {
    select_code_theme(owner, SharedString::default(), cx);
    select.update(cx, |select, cx| {
        select.set_selected_value(&default_color_scheme_label(), window, cx);
    });
}

/// What the code theme Select shows.
pub(in crate::app) fn selected_code_theme(cx: &App) -> SharedString {
    cx.try_global::<CodeTheme>()
        .map(|code| code.name.clone())
        .unwrap_or_default()
}

/// What confirming a code theme does.
pub(in crate::app) fn select_code_theme(
    owner: &WeakEntity<Condr>,
    value: SharedString,
    cx: &mut App,
) {
    let _ = owner.update(cx, |this, cx| this.set_code_theme(value, cx));
}

/// A searchable Select over Default and `names`, open on `current` (empty for Default).
pub(in crate::app) fn scheme_select<'a>(
    names: impl Iterator<Item = &'a str>,
    current: &SharedString,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Entity<ColorSchemeSelect> {
    let labels = std::iter::once(default_color_scheme_label())
        .chain(names.map(|name| SharedString::from(name.to_owned())))
        .collect::<Vec<SharedString>>();
    let selected = labels
        .iter()
        .position(|label| color_scheme_name(label) == *current)
        .map(IndexPath::new);
    cx.new(|cx| SelectState::new(SearchableVec::new(labels), selected, window, cx).searchable(true))
}
