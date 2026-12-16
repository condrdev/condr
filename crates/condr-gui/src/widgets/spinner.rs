//! A loading spinner as Kit's turns, once every 0.8 seconds easing in and out, but turned
//! by the window in the scene it already drew (GPUI's timed transformation): a long
//! connect or paste renders the view around it once, where Kit's `Spinner` renders that
//! view again every frame.

use gpui_kit::assets::IconName;
use gpui_kit::*;
use std::time::Duration;

/// The spinner in `color`; the caller sizes it.
pub(crate) fn spinner(color: Hsla) -> Svg {
    svg()
        .path(IconName::Loader.path())
        .flex_shrink_0()
        .text_color(color)
        .with_timed_transformation(
            TimedTransformation::rotation(Duration::from_millis(800), Transformation::default())
                .with_rotation_easing(Easing::EaseInOut),
        )
}
