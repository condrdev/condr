//! Settings' search (ADR 0108): the field topping the navigation, what it finds, the list
//! that takes the navigation's place while it holds a query, and the mark on the setting
//! it, or the update dot, went to.

use super::*;
use crate::app::search::name_pattern;
use crate::widgets::list_row::row_highlight;
use gpui_kit::base::{ReducedMotion, Transition, transition};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use rust_i18n::t;
use std::cmp::Reverse;

actions!(
    settings_search,
    [FindSetting, SelectPreviousSetting, SelectNextSetting]
);

/// The key context around the field, so Up and Down move through the list below it.
const CONTEXT: &str = "SettingsSearch";

/// The longest a setting gone to stays marked, unless the person clicks or scrolls in
/// Settings first, as in Kit's own.
const MARK_HOLD: Duration = Duration::from_secs(10);

/// What a setting scrolled to keeps above it.
const MARK_INSET: Pixels = px(16.);

pub(in crate::app) fn search_key_bindings() -> [KeyBinding; 3] {
    let find = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    let field = Some("SettingsSearch > Input");
    [
        KeyBinding::new(find, FindSetting, Some(SETTINGS_CONTEXT)),
        KeyBinding::new("up", SelectPreviousSetting, field),
        KeyBinding::new("down", SelectNextSetting, field),
    ]
}

/// A group of a page, or a row of one, by their English titles, or a row's id if it has
/// one: each keeps its own while the rows around it come and go.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::app) struct SettingPlace {
    group: Option<SharedString>,
    row: Option<SharedString>,
}

impl SettingPlace {
    /// About's row that says where the update check stands, where the update dot points.
    pub(in crate::app) fn update_status() -> Self {
        Self {
            group: Some(message!("settings.updates.title").english),
            row: Some(UPDATE_STATUS_ROW.into()),
        }
    }
}

/// One thing the search finds: a page, a group of one, or a row.
#[derive(Clone, Debug)]
pub(in crate::app) struct Found {
    page: SettingsPageId,
    group: Option<Message>,
    row: Option<Message>,
    description: Option<Message>,
    id: Option<&'static str>,
}

impl Found {
    fn page(page: SettingsPageId) -> Self {
        Self {
            page,
            group: None,
            row: None,
            description: None,
            id: None,
        }
    }

    pub(in crate::app) fn title(&self) -> Message {
        self.row
            .clone()
            .or_else(|| self.group.clone())
            .unwrap_or_else(|| self.page.title())
    }

    fn target(&self) -> SettingsTarget {
        if self.id == Some(LICENSES_ROW) {
            return SettingsTarget::Page(SettingsPageId::Licenses);
        }
        if self.group.is_none() && self.row.is_none() {
            return SettingsTarget::Page(self.page);
        }
        let english = |title: &Option<Message>| title.as_ref().map(|title| title.english.clone());
        SettingsTarget::Setting(
            self.page,
            SettingPlace {
                group: english(&self.group),
                row: self.id.map(Into::into).or_else(|| english(&self.row)),
            },
        )
    }

    /// The titles it stands under: a row's page and group, a group's page.
    fn under(&self) -> Vec<Message> {
        let page = (self.group.is_some() || self.row.is_some()).then(|| self.page.title());
        let group = self.row.is_some().then(|| self.group.clone()).flatten();
        page.into_iter().chain(group).collect()
    }

    /// Whether each of `words`, in lower case, is part of its title or description, or of
    /// what it stands under, at least one of them its own: a page's name alone finds the
    /// page rather than every row on it.
    fn spells(&self, words: &[String]) -> bool {
        let text = |messages: Vec<Message>| {
            messages
                .iter()
                .flat_map(|message| [&message.shown, &message.english])
                .map(|text| text.to_lowercase())
                .collect::<Vec<_>>()
        };
        let own = text(
            std::iter::once(self.title())
                .chain(self.description.clone())
                .collect(),
        );
        let under = text(self.under());
        let holds = |texts: &[String], word: &String| texts.iter().any(|text| text.contains(word));
        words.iter().any(|word| holds(&own, word))
            && words
                .iter()
                .all(|word| holds(&own, word) || holds(&under, word))
    }
}

/// The `entries` that `query` finds, best first: those whose title it matches as Search
/// matches a name, the shorter first among equals, so a name typed whole comes before
/// one that holds it; then those that spell it. Ties keep the order the pages list them.
fn rank(entries: Vec<Found>, query: &str) -> Vec<Found> {
    let pattern = name_pattern(query);
    let words = query
        .split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>();
    let mut matcher = Matcher::new(Config::DEFAULT);
    let mut buffer = Vec::new();
    let mut found = entries
        .into_iter()
        .filter_map(|entry| {
            let title = entry.title();
            let score = [&title.shown, &title.english]
                .into_iter()
                .filter_map(|text| {
                    let score = pattern.score(Utf32Str::new(text, &mut buffer), &mut matcher)?;
                    Some((score, Reverse(text.chars().count())))
                })
                .max();
            // `None` is below every score, so reversed it comes last.
            (score.is_some() || entry.spells(&words)).then_some((Reverse(score), entry))
        })
        .collect::<Vec<_>>();
    // Stable, so ties keep the pages' order.
    found.sort_by_key(|(score, _)| *score);
    found.into_iter().map(|(_, entry)| entry).collect()
}

/// The setting the search or the update dot went to, marked until its hold ends.
pub(super) struct SettingMark {
    place: SettingPlace,
    /// Fading out, or gone.
    faded: bool,
    /// The page has scrolled to it.
    reached: Rc<Cell<bool>>,
    _hold: Task<()>,
}

impl SettingsView {
    pub(super) fn search_field(window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(t!("settings.search")));
        cx.subscribe_in(
            &search,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.selected_result = 0;
                    this.results_scroll.set_offset(Point::default());
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.go_to_result(this.selected_result, window, cx)
                }
                InputEvent::Focus | InputEvent::Blur => {}
            },
        )
        .detach();
        search
    }

    /// What the field holds, `None` while that is nothing and the navigation shows.
    pub(in crate::app) fn search_query(&self, cx: &App) -> Option<String> {
        let query = self.search.read(cx).value();
        let query = query.trim();
        (!query.is_empty()).then(|| query.to_owned())
    }

    pub(super) fn searching(&self, window: &Window, cx: &App) -> bool {
        self.search.focus_handle(cx).is_focused(window)
    }

    pub(super) fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.clean(window, cx));
        cx.notify();
    }

    /// Cmd/Ctrl+F: the field, with what it holds selected.
    pub(super) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |search, cx| {
            search.focus(window, cx);
            search.select_all(window, cx);
        });
    }

    /// What `query` finds on App's pages and the picked Device's, read from the pages as
    /// they stand: a row that is not shown is not found. Workspaces is found by its name
    /// alone, its rows being the person's own.
    pub(in crate::app) fn find_settings(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Found> {
        let settings = cx.entity();
        let mut entries = Vec::new();
        for page in SettingsPageId::APP
            .into_iter()
            .chain(SettingsPageId::DEVICE)
        {
            if page == SettingsPageId::Repositories {
                if self.device_connected(cx) {
                    entries.push(Found::page(page));
                }
                continue;
            }
            let Some(built) = self.build_page(page, &settings, window, cx) else {
                continue;
            };
            entries.push(Found::page(page));
            for group in built.groups {
                if group.title.is_some() {
                    entries.push(Found {
                        group: group.title.clone(),
                        description: group.description,
                        ..Found::page(page)
                    });
                }
                entries.extend(
                    group
                        .items
                        .into_iter()
                        .filter(|item| item.title.is_some())
                        .map(|item| Found {
                            page,
                            group: group.title.clone(),
                            row: item.title,
                            description: item.description,
                            id: item.id,
                        }),
                );
            }
        }
        rank(entries, query)
    }

    pub(super) fn select_result(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(query) = self.search_query(cx) else {
            return;
        };
        let count = self.find_settings(&query, window, cx).len();
        self.selected_result = if forward {
            (self.selected_result + 1).min(count.saturating_sub(1))
        } else {
            self.selected_result.saturating_sub(1)
        };
        self.results_scroll.scroll_to_item(self.selected_result);
        cx.notify();
    }

    /// Goes to what row `index` of the list found, the keyboard staying in the field so the
    /// next one is a key away.
    pub(in crate::app) fn go_to_result(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(query) = self.search_query(cx) else {
            return;
        };
        let Some(found) = self
            .find_settings(&query, window, cx)
            .into_iter()
            .nth(index)
        else {
            return;
        };
        self.selected_result = index;
        self.search
            .update(cx, |search, cx| search.focus(window, cx));
        self.navigate(found.target(), window, cx);
        cx.notify();
    }

    /// The field topping the navigation.
    pub(super) fn render_search_field(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .debug_selector(|| "settings-search".into())
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &SelectPreviousSetting, window, cx| {
                this.select_result(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectNextSetting, window, cx| {
                this.select_result(true, window, cx)
            }))
            .w_full()
            .px_3()
            .pt_3()
            // The list below paints over what reaches it, the field's focus ring too.
            .pb_1()
            .child(
                Input::new(&self.search)
                    .prefix(Icon::new(IconName::Search).small())
                    .cleanable(true),
            )
    }

    /// What the search found, in the navigation's place.
    pub(super) fn render_results(
        &self,
        query: &str,
        results: Vec<Found>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        // A Device's name where there are several, as Search has it.
        let devices = device_choices(&self.owner, cx);
        let device = (devices.len() > 1)
            .then(|| {
                devices
                    .into_iter()
                    .find(|(key, _)| *key == self.selected_device)
            })
            .flatten()
            .map(|(_, label)| format!(" · {label}"))
            .unwrap_or_default();
        let note =
            |text: Cow<'static, str>| div().px_2().py_1().text_sm().text_color(muted).child(text);
        let nothing = results
            .is_empty()
            .then(|| note(t!("search.empty.no_match", query = query)));
        let rows = results.into_iter().enumerate().map(|(index, found)| {
            let under = found.under();
            let under = if under.is_empty() {
                if found.page.is_device() {
                    t!("settings.section.device").into_owned()
                } else {
                    t!("settings.section.app").into_owned()
                }
            } else {
                under
                    .iter()
                    .map(|title| title.shown.as_ref())
                    .collect::<Vec<_>>()
                    .join(" › ")
            };
            let device = if found.page.is_device() { &device } else { "" };
            let row = v_flex()
                .id(("settings-result", index))
                .debug_selector(move || format!("settings-result-{index}"))
                .w_full()
                .flex_none()
                .px_2()
                .py_1()
                .rounded(theme.radius)
                .cursor_pointer()
                .text_sm()
                .child(div().truncate().child(found.title().shown))
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .truncate()
                        .child(format!("{under}{device}")),
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.go_to_result(index, window, cx)),
                );
            row_highlight(row, index == self.selected_result, cx)
        });
        v_flex()
            .id("settings-results")
            .debug_selector(|| "settings-results".into())
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.results_scroll)
            .px_3()
            .pt_2()
            .pb_3()
            .gap_0p5()
            .children(rows)
            .children(nothing)
            .when(!self.device_connected(cx), |list| {
                list.child(note(t!("settings.device_offline")))
            })
    }

    pub(super) fn mark_setting(&mut self, place: SettingPlace, cx: &mut Context<Self>) {
        self.mark = Some(SettingMark {
            place,
            faded: false,
            reached: Rc::default(),
            _hold: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(MARK_HOLD).await;
                let _ = this.update(cx, |this, cx| this.fade_mark(cx));
            }),
        });
    }

    fn fade_mark(&mut self, cx: &mut Context<Self>) {
        if let Some(mark) = self.mark.as_mut().filter(|mark| !mark.faded) {
            mark.faded = true;
            cx.notify();
        }
    }

    /// Whether a setting is marked and not fading.
    #[cfg(all(test, feature = "test-support"))]
    pub(in crate::app) fn marks_a_setting(&self) -> bool {
        self.mark.as_ref().is_some_and(|mark| !mark.faded)
    }

    /// Marks on `page` the setting gone to, if the page still has it.
    pub(super) fn draw_mark(&self, page: &mut SettingsPage) {
        let Some(mark) = &self.mark else {
            return;
        };
        let named = |title: &Option<Message>, name: &Option<SharedString>| {
            title.as_ref().map(|title| &title.english) == name.as_ref()
        };
        let element = MarkElement {
            id: format!("settings-mark-{:?}", mark.place).into(),
            faded: mark.faded,
            reached: mark.reached.clone(),
            scroll: self.scroll.clone(),
        };
        // Groups may share a title, none at all being one; a row's own tells them apart.
        let mut groups = page
            .groups
            .iter_mut()
            .filter(|group| named(&group.title, &mark.place.group));
        if mark.place.row.is_none() {
            if let Some(group) = groups.next() {
                group.mark(element);
            }
        } else if let Some(item) = groups
            .flat_map(|group| &mut group.items)
            .find(|item| match item.id {
                Some(id) => mark.place.row.as_deref() == Some(id),
                None => named(&item.title, &mark.place.row),
            })
        {
            item.mark(element);
        }
    }

    /// Fades the mark when the person clicks or scrolls in Settings. Over the whole of it
    /// and on the way down, so it hears what an element inside stops.
    pub(super) fn mark_listener(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let fade = move |phase: DispatchPhase, at: Point<Pixels>, cx: &mut App| {
                    if phase == DispatchPhase::Capture && bounds.contains(&at) {
                        let _ = view.update(cx, |this, cx| this.fade_mark(cx));
                    }
                };
                let press = fade.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    press(phase, event.position, cx)
                });
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                    fade(phase, event.position, cx)
                });
            },
        )
        .absolute()
        .size_full()
    }
}

/// The tint under a marked setting. The first time it is laid out it scrolls the page to
/// itself, unless it already shows.
#[derive(IntoElement)]
struct MarkElement {
    id: SharedString,
    faded: bool,
    reached: Rc<Cell<bool>>,
    scroll: ScrollHandle,
}

impl RenderOnce for MarkElement {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let motion = &cx.theme().motion;
        // A fade moves nothing, so it plays under reduced motion too.
        let fade = Transition::new(motion.duration_slow)
            .easing(motion.easing_exit.clone())
            .reduced_motion(ReducedMotion::Continue);
        let strength = if self.faded { 0. } else { 1. };
        let strength = transition(ElementId::from(self.id), strength, fade, window, cx);
        let Self {
            reached, scroll, ..
        } = self;
        div()
            .debug_selector(|| "settings-mark".into())
            .absolute()
            .inset_0()
            .child(
                // Past the row on every side, so its text does not touch the tint's edge.
                div()
                    .absolute()
                    .inset_neg_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().selection.opacity(strength)),
            )
            .child(
                canvas(
                    move |bounds, window, cx| {
                        if reached.replace(true) {
                            return;
                        }
                        let viewport = scroll.bounds();
                        if bounds.top() >= viewport.top() && bounds.bottom() <= viewport.bottom() {
                            return;
                        }
                        let mut offset = scroll.offset();
                        offset.y += viewport.top() + MARK_INSET - bounds.top();
                        scroll.set_offset(offset);
                        window.defer(cx, |window, _| window.refresh());
                    },
                    |_, _, _, _| {},
                )
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    // Not `use super::*`: it would glob in `gpui_kit::test` and shadow the built-in attribute.
    use super::{Found, Message, SettingsPageId, rank};

    fn message(shown: &'static str, english: &'static str) -> Message {
        Message {
            shown: shown.into(),
            english: english.into(),
        }
    }

    /// A few rows as the Chinese interface shows them, under pages named in English.
    fn entries() -> Vec<Found> {
        let page = SettingsPageId::Appearance;
        let terminal = || Some(message("终端", "Terminal"));
        let syntax = || Some(message("语法高亮", "Syntax"));
        let row = |group, title, description| Found {
            page,
            group,
            row: Some(title),
            description: Some(description),
            id: None,
        };
        let size = || message("字号", "Font size");
        let pixels = || message("单位为像素。", "In pixels.");
        vec![
            Found::page(page),
            Found {
                group: terminal(),
                ..Found::page(page)
            },
            row(
                terminal(),
                message("字体", "Font"),
                message("终端中使用的字体。", "Font family used in terminals."),
            ),
            row(terminal(), size(), pixels()),
            Found {
                group: syntax(),
                ..Found::page(page)
            },
            row(syntax(), size(), pixels()),
        ]
    }

    /// Each match as its group and title.
    fn found(query: &str) -> Vec<String> {
        rank(entries(), query)
            .into_iter()
            .map(|found| {
                let group = found.group.as_ref().map_or("", |group| &group.shown);
                format!("{group}/{}", found.title().shown)
            })
            .collect()
    }

    #[test]
    fn a_title_is_found_in_the_language_shown_and_in_english() {
        assert_eq!(found("字号"), ["终端/字号", "语法高亮/字号"]);
        assert_eq!(found("font size"), ["终端/字号", "语法高亮/字号"]);
        assert_eq!(found("FNT SZ"), ["终端/字号", "语法高亮/字号"]);
    }

    #[test]
    fn a_title_comes_before_a_description() {
        // The group by its name, then the row whose description says it, and not the row
        // that only stands under it.
        assert_eq!(found("终端"), ["终端/终端", "终端/字体"]);
        // A description is matched as written, not letter by letter.
        assert_eq!(found("像素"), ["终端/字号", "语法高亮/字号"]);
        assert!(found("单素").is_empty());
    }

    #[test]
    fn a_name_typed_whole_comes_before_one_that_holds_it() {
        assert_eq!(found("font")[0], "终端/字体");
        let page = SettingsPageId::Shortcuts;
        let row = |title| Found {
            row: Some(title),
            ..Found::page(page)
        };
        let entries = vec![
            row(message("在终端中查找", "Find in terminal")),
            row(message("终端", "Terminal")),
        ];
        assert_eq!(rank(entries, "terminal")[0].title().english, "Terminal");
    }

    #[test]
    fn a_page_or_group_narrows_other_words_and_finds_no_row_alone() {
        assert_eq!(found("终端 字号"), ["终端/字号"]);
        assert_eq!(found("size terminal"), ["终端/字号"]);
        assert_eq!(found("appearance syntax size"), ["语法高亮/字号"]);
        assert_eq!(found("appearance"), ["/Appearance"]);
        assert!(found("syntax nothing").is_empty());
    }
}
