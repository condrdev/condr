//! Settings' pages, groups and rows, drawn by Condr itself (ADR 0089). A row's control and
//! a group's own content are made when the page is laid out, after `SettingsView` rendered,
//! so they can read the view and the main window's state through their handles.

use super::*;
use gpui_kit::component::group_box::{GroupBox, GroupBoxVariants as _};
use gpui_kit::component::label::Label;
use gpui_kit::component::switch::Switch;
use rust_i18n::t;
use std::rc::Rc;

type Make = Box<dyn FnOnce(&mut Window, &mut App) -> AnyElement>;
type Action = Box<dyn Fn(&mut Window, &mut App)>;

/// What a page shows: its title, after a button back to the page it was opened from; its
/// groups top to bottom, or one element that fills the page and scrolls itself; and a
/// footer that stays below them.
pub(in crate::app) struct SettingsPage {
    pub(in crate::app) title: SharedString,
    pub(in crate::app) back: Option<(SharedString, Action)>,
    pub(in crate::app) groups: Vec<SettingsGroup>,
    pub(in crate::app) fill: Option<AnyElement>,
    pub(in crate::app) footer: Option<AnyElement>,
}

impl SettingsPage {
    pub(in crate::app) fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            back: None,
            groups: Vec::new(),
            fill: None,
            footer: None,
        }
    }

    /// A button before the title that goes back to the page this one was opened from,
    /// named by its tooltip.
    pub(in crate::app) fn back(
        mut self,
        tooltip: impl Into<SharedString>,
        back: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.back = Some((tooltip.into(), Box::new(back)));
        self
    }

    pub(in crate::app) fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    pub(in crate::app) fn fill(mut self, body: impl IntoElement) -> Self {
        self.fill = Some(body.into_any_element());
        self
    }

    pub(in crate::app) fn group(mut self, group: SettingsGroup) -> Self {
        self.groups.push(group);
        self
    }

    pub(in crate::app) fn groups(
        mut self,
        groups: impl IntoIterator<Item = SettingsGroup>,
    ) -> Self {
        self.groups.extend(groups);
        self
    }
}

/// A box of rows under an optional title and a line saying what they are for.
#[derive(IntoElement)]
pub(in crate::app) struct SettingsGroup {
    pub(super) title: Option<Message>,
    pub(super) description: Option<Message>,
    pub(super) items: Vec<GroupItem>,
    flush: bool,
    action: Option<AnyElement>,
    mark: Option<AnyElement>,
}

/// A row of a group, with what Settings' search finds it by; an element without a title
/// is found by nothing (ADR 0108).
pub(in crate::app) struct GroupItem {
    pub(super) title: Option<Message>,
    pub(super) description: Option<Message>,
    pub(super) id: Option<&'static str>,
    element: AnyElement,
}

/// What a group takes as a row. A `SettingRow` is no element of its own, so it cannot
/// join a group without what the search finds it by.
pub(in crate::app) trait IntoGroupItem {
    fn into_group_item(self) -> GroupItem;
}

impl<E: IntoElement> IntoGroupItem for E {
    fn into_group_item(self) -> GroupItem {
        GroupItem {
            title: None,
            description: None,
            id: None,
            element: self.into_any_element(),
        }
    }
}

impl IntoGroupItem for SettingRow {
    fn into_group_item(self) -> GroupItem {
        GroupItem {
            title: Some(self.title.clone()),
            description: self.description.clone(),
            id: self.id,
            element: lazy(move |window, cx| self.render(window, cx)).into_any_element(),
        }
    }
}

impl GroupItem {
    /// `mark` drawn under the row, for the one a search went to.
    pub(super) fn mark(&mut self, mark: impl IntoElement) {
        let row = std::mem::replace(&mut self.element, Empty.into_any_element());
        self.element = marked(mark, row).into_any_element();
    }
}

/// `element` over `mark`, which fills it.
fn marked(mark: impl IntoElement, element: impl IntoElement) -> Div {
    div().relative().w_full().child(mark).child(element)
}

impl SettingsGroup {
    pub(in crate::app) fn new() -> Self {
        Self {
            title: None,
            description: None,
            items: Vec::new(),
            flush: false,
            action: None,
            mark: None,
        }
    }

    /// `mark` drawn under the whole group, for the one a search went to.
    pub(super) fn mark(&mut self, mark: impl IntoElement) {
        self.mark = Some(mark.into_any_element());
    }

    /// A button at the title's far end; a group without a title shows none.
    pub(in crate::app) fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }

    /// Rows that reach the box's border and draw their own dividers, as a list's do.
    pub(in crate::app) fn flush(mut self) -> Self {
        self.flush = true;
        self
    }

    pub(in crate::app) fn title(mut self, title: impl Into<Message>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// The line under the title; a group without a title shows none.
    pub(in crate::app) fn description(mut self, description: impl Into<Message>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub(in crate::app) fn item(mut self, item: impl IntoGroupItem) -> Self {
        self.items.push(item.into_group_item());
        self
    }

    /// A row that draws its own title, which the search finds it by.
    pub(in crate::app) fn named_item(
        mut self,
        title: impl Into<Message>,
        item: impl IntoElement,
    ) -> Self {
        self.items.push(GroupItem {
            title: Some(title.into()),
            ..item.into_group_item()
        });
        self
    }

    pub(in crate::app) fn items<E: IntoElement>(
        mut self,
        items: impl IntoIterator<Item = E>,
    ) -> Self {
        self.items
            .extend(items.into_iter().map(IntoGroupItem::into_group_item));
        self
    }
}

impl RenderOnce for SettingsGroup {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let group = GroupBox::new()
            .outline()
            .when_some(self.title, |group, title| {
                group.title(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .child(
                            v_flex().gap_1().child(title.shown).children(
                                self.description
                                    .map(|line| div().text_sm().child(line.shown)),
                            ),
                        )
                        .children(self.action),
                )
            })
            .gap_4()
            .when(self.flush, |group| {
                group.content_style(StyleRefinement::default().p_0().gap_0())
            })
            .children(self.items.into_iter().map(|item| item.element));
        match self.mark {
            Some(mark) => marked(mark, group).into_any_element(),
            None => group.into_any_element(),
        }
    }
}

/// An element made when the page is laid out rather than when it is built.
#[derive(IntoElement)]
pub(in crate::app) struct Lazy(Make);

pub(in crate::app) fn lazy<E: IntoElement>(
    make: impl FnOnce(&mut Window, &mut App) -> E + 'static,
) -> Lazy {
    Lazy(Box::new(move |window, cx| {
        make(window, cx).into_any_element()
    }))
}

impl RenderOnce for Lazy {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        (self.0)(window, cx)
    }
}

/// One setting: its title and description, its control beside them or, for a tall one,
/// under them, and a reset button while it differs from its default.
pub(in crate::app) struct SettingRow {
    title: Message,
    description: Option<Message>,
    id: Option<&'static str>,
    control: Make,
    reset: Option<Reset>,
    disabled: bool,
    vertical: bool,
}

struct Reset {
    id: &'static str,
    dirty: Box<dyn FnOnce(&App) -> bool>,
    reset: Action,
}

impl SettingRow {
    pub(in crate::app) fn new<E: IntoElement>(
        title: impl Into<Message>,
        control: impl FnOnce(&mut Window, &mut App) -> E + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            description: None,
            id: None,
            control: Box::new(move |window, cx| control(window, cx).into_any_element()),
            reset: None,
            disabled: false,
            vertical: false,
        }
    }

    pub(in crate::app) fn description(mut self, description: impl Into<Message>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// What Settings knows the row by where its title changes with what it says, so a mark
    /// stays on it.
    pub(in crate::app) fn id(mut self, id: &'static str) -> Self {
        self.id = Some(id);
        self
    }

    /// Dimmed; the control disables itself, since only it knows how.
    pub(in crate::app) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// The control under the title, at the page's width.
    pub(in crate::app) fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }

    /// A reset button before the control while `dirty` says the value is not its default;
    /// `id` names it and its debug selector, `setting-reset-{id}`.
    pub(in crate::app) fn reset(
        mut self,
        id: &'static str,
        dirty: impl FnOnce(&App) -> bool + 'static,
        reset: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.reset = Some(Reset {
            id,
            dirty: Box::new(dirty),
            reset: Box::new(reset),
        });
        self
    }

    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let vertical = self.vertical;
        // Before the control, so a control keeps its place as the button comes and goes.
        let reset = self.reset.and_then(|reset| {
            (reset.dirty)(cx).then(|| {
                let id = reset.id;
                let action = reset.reset;
                Button::new(SharedString::from(format!("setting-reset-{id}")))
                    .debug_selector(move || format!("setting-reset-{id}"))
                    .icon(IconName::Undo2)
                    .ghost()
                    .xsmall()
                    .tooltip(t!("settings.reset"))
                    .accessibility_label(t!("settings.reset"))
                    .disabled(self.disabled)
                    .on_click(move |_, window, cx| action(window, cx))
            })
        });
        let label = v_flex()
            .map(|label| {
                if vertical {
                    label.w_full()
                } else {
                    // Wraps rather than push a wide control out of the row.
                    label.flex_1().min_w_0().max_w_3_5()
                }
            })
            .child(Label::new(self.title.shown).text_sm())
            .when_some(self.description, |label, description| {
                label.child(div().text_sm().text_color(muted).child(description.shown))
            });
        let control = h_flex()
            .gap_1()
            .items_center()
            .when(vertical, |control| control.w_full())
            .children(reset)
            .child((self.control)(window, cx));
        div()
            .w_full()
            .when(self.disabled, |row| row.opacity(0.5))
            .map(|row| {
                if vertical {
                    row.v_flex()
                } else {
                    row.h_flex().justify_between().items_center()
                }
            })
            .gap_3()
            .child(label)
            .child(control)
    }

    /// A switch showing what `get` reads.
    pub(in crate::app) fn switch(
        id: &'static str,
        title: impl Into<Message>,
        get: impl FnOnce(&App) -> bool + 'static,
        set: impl Fn(bool, &mut App) + 'static,
    ) -> Self {
        let title = title.into();
        Self::new(title.clone(), move |_, cx| {
            switch(id, title.shown, get(cx), set)
        })
    }

    /// A dropdown over `options`, each a stored value and its label, showing what `get`
    /// reads; with a `default`, a reset button while the value differs from it.
    pub(in crate::app) fn dropdown(
        id: &'static str,
        title: impl Into<Message>,
        options: Vec<(SharedString, SharedString)>,
        get: impl Fn(&App) -> SharedString + 'static,
        set: impl Fn(SharedString, &mut App) + 'static,
        default: Option<&'static str>,
    ) -> Self {
        let title = title.into();
        let (get, set) = (Rc::new(get), Rc::new(set));
        let row = Self::new(title.clone(), {
            let (get, set) = (get.clone(), set.clone());
            move |_, cx| {
                div()
                    .debug_selector(move || format!("setting-{id}"))
                    .child(dropdown(
                        id,
                        title.shown,
                        options,
                        get(cx),
                        move |value, cx| set(value, cx),
                    ))
            }
        });
        match default {
            Some(default) => row.reset(
                id,
                move |cx| get(cx) != default,
                move |_, cx| set(default.into(), cx),
            ),
            None => row,
        }
    }
}

/// A switch for a setting; `title` is its accessible name.
pub(in crate::app) fn switch(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    checked: bool,
    set: impl Fn(bool, &mut App) + 'static,
) -> Switch {
    Switch::new(id)
        .accessibility_label(title.into())
        .checked(checked)
        .on_click(move |checked: &bool, _, cx| set(*checked, cx))
}

/// A button showing the chosen option's label that opens the options as a menu, as Kit's
/// setting dropdown did; `options` pairs each stored value with its label.
pub(in crate::app) fn dropdown(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    options: Vec<(SharedString, SharedString)>,
    value: SharedString,
    set: impl Fn(SharedString, &mut App) + 'static,
) -> impl IntoElement {
    let label = options
        .iter()
        .find(|(option, _)| *option == value)
        .map_or_else(|| value.clone(), |(_, label)| label.clone());
    let set = Rc::new(set);
    Button::new(id)
        .accessibility_label(format!("{}: {label}", title.into()))
        .label(label)
        .dropdown_caret(true)
        .outline()
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            options.iter().fold(menu, |menu, (option, label)| {
                let set = set.clone();
                let option = option.clone();
                menu.item(
                    PopupMenuItem::new(label.clone())
                        .checked(option == value)
                        .on_click(move |_, _, cx| set(option.clone(), cx)),
                )
            })
        })
}
