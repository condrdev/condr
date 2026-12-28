//! A Chat at the font size of Settings (ADR 0115). Everything in it is measured in rems, so it
//! is drawn with a rem of its own; what is not the Chat's, a menu it opens, or has that size
//! already, a diff, takes the interface's again.

use super::view::ChatView;
use crate::app::settings::TerminalFont;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::DropdownMenu;
use gpui_kit::component::{ActiveTheme as _, Selectable};
use gpui_kit::*;

impl ChatView {
    /// The view as its Pane holds it, at the font size chosen.
    pub(in crate::app) fn sized(view: Entity<Self>, cx: &App) -> AtRem {
        let rem = view.read(cx).rem(cx);
        // It says itself when it changed.
        at_rem(
            rem,
            AnyView::from(view).cached(StyleRefinement::default().size_full()),
        )
    }

    fn rem(&self, cx: &App) -> Pixels {
        cx.theme().font_size * self.scale()
    }

    /// How much larger the Chat's text is than by default.
    pub(super) fn scale(&self) -> f32 {
        self.facts.font_size / TerminalFont::DEFAULT_SIZE
    }

    /// `button` for a menu `at_interface_size`, itself of the Chat's size.
    pub(super) fn menu_button(&self, button: Button, cx: &App) -> MenuButton {
        MenuButton {
            button,
            rem: self.rem(cx),
        }
    }
}

/// `child` as if it stood outside the Chat.
pub(super) fn at_interface_size(child: impl IntoElement, cx: &App) -> AtRem {
    at_rem(cx.theme().font_size, child)
}

fn at_rem(rem: Pixels, child: impl IntoElement) -> AtRem {
    AtRem {
        rem,
        child: child.into_any_element(),
    }
}

/// An element drawn with a rem of its own, and what it defers too.
pub(in crate::app) struct AtRem {
    rem: Pixels,
    child: AnyElement,
}

impl Element for AtRem {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        window.with_rem_size(Some(self.rem), |window| {
            (self.child.request_layout(window, cx), ())
        })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(self.rem), |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_rem_size(Some(self.rem), |window| self.child.paint(window, cx));
    }
}

/// A button that opens a menu of another size than its own.
pub(super) struct MenuButton {
    button: Button,
    rem: Pixels,
}

impl Styled for MenuButton {
    fn style(&mut self) -> &mut StyleRefinement {
        self.button.style()
    }
}

impl InteractiveElement for MenuButton {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.button.interactivity()
    }
}

impl Selectable for MenuButton {
    fn selected(mut self, selected: bool) -> Self {
        self.button = self.button.selected(selected);
        self
    }

    fn is_selected(&self) -> bool {
        self.button.is_selected()
    }

    fn open(mut self, open: bool) -> Self {
        self.button = self.button.open(open);
        self
    }

    fn is_open(&self) -> bool {
        self.button.is_open()
    }
}

impl DropdownMenu for MenuButton {}

impl IntoElement for MenuButton {
    type Element = AtRem;

    fn into_element(self) -> AtRem {
        at_rem(self.rem, self.button)
    }
}
