//! A dropdown button in a row beside other things.

use gpui_kit::*;

/// `dropdown` capped at the room its row leaves, a long label ending in an ellipsis: Kit's
/// dropdown never shrinks in a flex row; a block parent caps it.
pub(crate) fn capped_dropdown(dropdown: impl IntoElement) -> Div {
    div().min_w_0().child(dropdown)
}
