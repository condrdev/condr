use super::*;
use crate::app::syntax::{self, CodeTheme};
use crate::fonts::{DEFAULT_FAMILY, Substitution};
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

/// The font every Terminal renders with. Lives on the Appearance page.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct TerminalFont {
    /// As chosen, empty for the bundled default; `crate::fonts::drawn` says what it draws
    /// as (ADR 0101).
    pub family: SharedString,
    pub size: f32,
}

impl TerminalFont {
    pub(in crate::app) const MIN_SIZE: f32 = 6.;
    pub(in crate::app) const MAX_SIZE: f32 = 72.;

    /// Whole pixels within bounds: the stepper moves by one and shows integers, so a
    /// hand-edited `13.5` becomes 14 rather than a value the UI cannot display.
    pub(in crate::app) fn clamp_size(size: f32) -> f32 {
        if size.is_finite() {
            size.round().clamp(Self::MIN_SIZE, Self::MAX_SIZE)
        } else {
            Self::default().size
        }
    }

    /// What the theme and the config file get: an empty family falls back to the
    /// default and the size is clamped. The typed value itself stays as is.
    pub(in crate::app) fn normalized(&self) -> Self {
        Self {
            family: if self.family.trim().is_empty() {
                Self::default().family
            } else {
                self.family.clone()
            },
            size: Self::clamp_size(self.size),
        }
    }
}

impl Default for TerminalFont {
    fn default() -> Self {
        Self {
            family: SharedString::default(),
            size: Theme::default().mono_font_size.as_f32(),
        }
    }
}

/// The Terminal reads its font from the theme's mono font, which a mode change keeps. A
/// family that cannot be drawn gives the default its place (ADR 0101).
pub(in crate::app) fn apply_terminal_font(font: &TerminalFont, cx: &mut App) {
    let (family, _) = crate::fonts::drawn(&font.family, cx);
    let theme = Theme::global_mut(cx);
    theme.mono_font_family = family;
    theme.mono_font_size = px(font.size);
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

/// What the Font dropdown shows, empty for Default; tests read it without the widget.
#[cfg(all(test, feature = "test-support"))]
pub(in crate::app) fn terminal_font_family(
    settings: &Entity<SettingsView>,
    cx: &App,
) -> Option<SharedString> {
    settings
        .read(cx)
        .font_family
        .read(cx)
        .selected_value()
        .cloned()
}

/// What picking a family in the Font dropdown does; tests call it without the widget.
#[cfg(all(test, feature = "test-support"))]
pub(in crate::app) fn select_terminal_font_family(
    settings: &Entity<SettingsView>,
    family: SharedString,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| this.choose_font(family, cx));
}

/// Whether the terminal font is not the default, so its reset button shows.
pub(in crate::app) fn terminal_font_family_is_dirty(owner: &WeakEntity<Condr>, cx: &App) -> bool {
    owner
        .upgrade()
        .is_some_and(|owner| !owner.read(cx).terminal_font.family.is_empty())
}

/// What the Font reset button does: back to Default, in the preference and the dropdown.
pub(in crate::app) fn reset_terminal_font_family(
    settings: &Entity<SettingsView>,
    window: &mut Window,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| {
        this.choose_font(SharedString::default(), cx);
        this.font_family.update(cx, |select, cx| {
            select.set_selected_value(&SharedString::default(), window, cx)
        });
    });
}

/// One entry of the Font dropdown: a family, or the default as an empty one. Each shows in
/// its own font, as herdr's does, unless it would not draw as itself.
#[derive(Clone)]
pub(in crate::app) struct FontChoice {
    family: SharedString,
    preview: bool,
}

impl FontChoice {
    fn shown(&self) -> AnyElement {
        let family = if self.family.is_empty() {
            SharedString::new_static(DEFAULT_FAMILY)
        } else {
            self.family.clone()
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
        if self.family.is_empty() {
            t!("settings.appearance.default_font", family = DEFAULT_FAMILY).into()
        } else {
            self.family.clone()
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

/// The Font dropdown's entries: Default, then `families`, then `chosen` where they lack it,
/// as they do a family that is not installed.
pub(in crate::app) fn font_choices(
    families: Vec<SharedString>,
    chosen: &SharedString,
    cx: &App,
) -> SearchableVec<FontChoice> {
    let mut choices: Vec<FontChoice> = std::iter::once(SharedString::default())
        .chain(families)
        .map(|family| FontChoice {
            family,
            preview: true,
        })
        .collect();
    if !choices.iter().any(|choice| choice.family == *chosen) {
        choices.push(FontChoice {
            family: chosen.clone(),
            preview: crate::fonts::drawn(chosen, cx).0 == *chosen,
        });
    }
    SearchableVec::new(choices)
}

/// The Font row: the dropdown, its reset, and under it why the terminal draws with another
/// font than the one chosen, when it does (ADR 0101).
fn font_family_item(
    owner: &WeakEntity<Condr>,
    settings: &Entity<SettingsView>,
    select: &Entity<FontSelect>,
    cx: &App,
) -> SettingRow {
    let chosen = owner
        .upgrade()
        .map(|owner| owner.read(cx).terminal_font.family.clone())
        .unwrap_or_default();
    let description = match crate::fonts::drawn(&chosen, cx).1 {
        None => message!("settings.appearance.font_description"),
        Some(Substitution::NotInstalled) => message!(
            "settings.appearance.font_not_installed",
            family = chosen,
            default = DEFAULT_FAMILY
        ),
        Some(Substitution::Undrawable) => message!(
            "settings.appearance.font_undrawable",
            family = chosen,
            default = DEFAULT_FAMILY
        ),
    };
    let shown = select.clone();
    let dirty_owner = owner.clone();
    let reset_settings = settings.clone();
    SettingRow::new(message!("settings.appearance.font"), move |_, _| {
        scheme_select_field("terminal-font-family", &shown)
    })
    .reset(
        "terminal-font-family",
        move |cx| terminal_font_family_is_dirty(&dirty_owner, cx),
        move |window, cx| reset_terminal_font_family(&reset_settings, window, cx),
    )
    .description(description)
}

/// What the Font size field shows.
pub(in crate::app) fn terminal_font_size(settings: &Entity<SettingsView>, cx: &App) -> f64 {
    f64::from(settings.read(cx).font_draft.size)
}

/// What the Font size field does on every change.
pub(in crate::app) fn select_terminal_font_size(
    settings: &Entity<SettingsView>,
    size: f64,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| {
        this.font_draft.size = size as f32;
        this.commit_font(cx);
    });
}

/// What the Font size stepper buttons do: one pixel at a time, within bounds.
pub(in crate::app) fn step_terminal_font_size(
    settings: &Entity<SettingsView>,
    delta: f32,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| {
        this.font_draft.size = TerminalFont::clamp_size(this.font_draft.size + delta);
        this.commit_font(cx);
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
    font_family: &Entity<FontSelect>,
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
        .group(
            SettingsGroup::new()
                .title(message!("settings.terminal"))
                .item(font_family_item(owner, settings, font_family, cx))
                .item(
                    terminal_font_size_row(settings)
                        .description(message!("settings.appearance.font_size_description")),
                )
                .item(color_scheme_item(owner, ThemeMode::Dark, dark_color_scheme))
                .item(color_scheme_item(
                    owner,
                    ThemeMode::Light,
                    light_color_scheme,
                )),
        )
        .group(
            SettingsGroup::new()
                .title(message!("settings.appearance.syntax"))
                .item(code_font_size_item(owner))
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

/// The terminal's font size, as Appearance and First-run setup show it.
pub(in crate::app) fn terminal_font_size_row(settings: &Entity<SettingsView>) -> SettingRow {
    let (size_get, size_set, size_dirty) = (settings.clone(), settings.clone(), settings.clone());
    let default_size = TerminalFont::default().size;
    SettingRow::new(message!("settings.appearance.font_size"), move |_, cx| {
        let settings = size_get.clone();
        font_size_stepper(
            "terminal-font-size",
            terminal_font_size(&size_get, cx) as f32,
            move |delta, cx| step_terminal_font_size(&settings, delta, cx),
        )
    })
    .reset(
        "terminal-font-size",
        move |cx| terminal_font_size(&size_dirty, cx) != f64::from(default_size),
        move |_, cx| select_terminal_font_size(&size_set, f64::from(default_size), cx),
    )
}

/// A stepper rather than a text field: the number widget rewrites half-typed values that
/// leave its range, and one pixel at a time is how a font size gets tuned anyway. `id`
/// names the buttons and their test selectors.
fn font_size_stepper(
    id: &'static str,
    size: f32,
    step: impl Fn(f32, &mut App) + Clone + 'static,
) -> Div {
    let button = |direction: &'static str, icon, delta: f32, enabled: bool| {
        let step = step.clone();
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
                    .on_click(move |_, _, cx| step(delta, cx)),
            )
    };
    h_flex()
        .gap_2()
        .items_center()
        .child(button(
            "decrease",
            IconName::Minus,
            -1.,
            size > TerminalFont::MIN_SIZE,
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
            size < TerminalFont::MAX_SIZE,
        ))
}

/// The Preview Pane's font size, apart from the terminal's; both start at the
/// theme's mono font size.
fn code_font_size_item(owner: &WeakEntity<Condr>) -> SettingRow {
    let get = owner.clone();
    let dirty = owner.clone();
    let reset = owner.clone();
    let default_size = TerminalFont::default().size;
    SettingRow::new(message!("settings.appearance.font_size"), move |_, cx| {
        let owner = get.clone();
        font_size_stepper(
            "code-font-size",
            code_font_size(&get, cx),
            move |delta, cx| step_code_font_size(&owner, delta, cx),
        )
    })
    .reset(
        "code-font-size",
        move |cx| code_font_size(&dirty, cx) != default_size,
        move |_, cx| {
            let _ = reset.update(cx, |this, cx| this.set_code_font_size(default_size, cx));
        },
    )
    .description(message!("settings.appearance.font_size_description"))
}

/// What the Syntax Font size stepper shows.
pub(in crate::app) fn code_font_size(owner: &WeakEntity<Condr>, cx: &App) -> f32 {
    owner
        .upgrade()
        .map_or(TerminalFont::default().size, |owner| {
            owner.read(cx).code_font_size
        })
}

/// What the Syntax Font size stepper buttons do: one pixel at a time.
pub(in crate::app) fn step_code_font_size(owner: &WeakEntity<Condr>, delta: f32, cx: &mut App) {
    let _ = owner.update(cx, |this, cx| {
        this.set_code_font_size(this.code_font_size + delta, cx)
    });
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
    pub(in crate::app) fn set_terminal_font(&mut self, font: TerminalFont, cx: &mut Context<Self>) {
        let font = font.normalized();
        if self.terminal_font == font {
            return;
        }
        self.terminal_font = font;
        apply_terminal_font(&self.terminal_font, cx);
        self._font_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FONT_SAVE_DEBOUNCE).await;
            // Notify so a save error reaches the UI without waiting for another event.
            let _ = this.update(cx, |this, cx| {
                this.save_terminal_font(cx);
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

    /// Clamped like the terminal's; saving is debounced so a run of stepper clicks
    /// rewrites the file once.
    pub(in crate::app) fn set_code_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        let size = TerminalFont::clamp_size(size);
        if self.code_font_size == size {
            return;
        }
        self.code_font_size = size;
        cx.notify();
        // Settings shows the new size too.
        cx.refresh_windows();
        self._code_font_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FONT_SAVE_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| {
                this.save_code_font_size(cx);
                cx.notify();
            });
        }));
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
