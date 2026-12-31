//! Something that opens or closes in place, cut off below at the height it has come to, so
//! what stands under it moves along instead of jumping. Kit's `MotionReveal` learns a height
//! only from a frame drawn at none of it, which what is open and closes would flash.

use gpui_kit::base::TransitionId;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(super) struct Reveal {
    id: ElementId,
    shown: f32,
    child: AnyElement,
}

impl Reveal {
    /// `child` at `shown` of its height, from 0 to 1, and as faint. It is drawn whole in the
    /// frame before it begins to close, which is where its height is known from.
    pub(super) fn new(id: impl Into<TransitionId>, shown: f32, child: impl IntoElement) -> Self {
        Self {
            id: id.into().into(),
            shown,
            child: div()
                .w_full()
                .when(shown < 1., |this| this.opacity(shown))
                .child(child)
                .into_any_element(),
        }
    }
}

/// Cuts off above and below `bounds` alone: a frame may stand out at the sides.
fn mask(bounds: Bounds<Pixels>, window: &Window) -> ContentMask<Pixels> {
    let mut mask = window.content_mask();
    mask.bounds.origin.y = bounds.origin.y;
    mask.bounds.size.height = bounds.size.height;
    mask
}

impl Element for Reveal {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        if self.shown >= 1. {
            return (self.child.request_layout(window, cx), ());
        }
        let id = id.expect("a Reveal has an id");
        let height = window.with_element_state(id, |height: Option<Pixels>, _| {
            let height = height.unwrap_or_default();
            (height, height)
        });
        let mut style = Style {
            flex_shrink: 0.,
            ..Style::default()
        };
        style.size.width = relative(1.).into();
        style.size.height = (height * self.shown).into();
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let height = if self.shown >= 1. {
            self.child.prepaint(window, cx);
            bounds.size.height
        } else {
            let space = size(
                AvailableSpace::Definite(bounds.size.width),
                AvailableSpace::MinContent,
            );
            let whole = self.child.layout_as_root(space, window, cx);
            window.with_content_mask(Some(mask(bounds, window)), |window| {
                self.child.prepaint_at(bounds.origin, window, cx)
            });
            whole.height
        };
        let id = id.expect("a Reveal has an id");
        window.with_element_state(id, |_: Option<Pixels>, _| ((), height));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.shown >= 1. {
            return self.child.paint(window, cx);
        }
        window.with_content_mask(Some(mask(bounds, window)), |window| {
            self.child.paint(window, cx)
        });
    }
}
