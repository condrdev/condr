//! Where a conversation stands, a Chat's and a group chat's alike: at its end as it grows, or
//! where the person left it, with a way back down; and the room it has.

use super::host::Host;
use gpui_kit::base::TextSelection;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _};
use gpui_kit::*;
use rust_i18n::t;

/// How far beyond the window rows are built, which is also how early an earlier page is
/// asked for.
const OVERDRAW: Pixels = px(400.);

/// The list of a conversation, which follows its end.
pub(super) fn conversation() -> ListState {
    let list = ListState::new(0, ListAlignment::Top, OVERDRAW);
    list.set_follow_mode(FollowMode::Tail);
    list
}

/// There is more below, which new text does not scroll to.
pub(super) fn is_away(list: &ListState) -> bool {
    // As the scrollbar has it: the list knows no end of its own before every row was drawn.
    let above = -list.scroll_px_offset_for_scrollbar().y;
    !list.is_following_tail() && above + px(1.) < list.max_offset_for_scrollbar().y
}

/// The conversation stays put while text in it is selected, whatever is added. `held` is
/// whether it does.
pub(super) fn hold_selection(list: &ListState, held: &mut bool, window: &mut Window, cx: &mut App) {
    let selected = TextSelection::has_selection(window, cx);
    if selected == std::mem::replace(held, selected) {
        return;
    }
    if selected {
        list.set_follow_mode(FollowMode::Normal);
    } else {
        let top = list.logical_scroll_top();
        list.set_follow_mode(FollowMode::Tail);
        // Where it is; the list follows on from here if that is the end.
        list.scroll_to(top);
    }
}

/// The way back down; `says` what waits there, if anything does.
pub(super) fn jump_button<H: Host>(
    says: Option<SharedString>,
    follow: fn(&mut H, &mut Context<H>),
    cx: &mut Context<H>,
) -> Button {
    let theme = cx.theme();
    let button = Button::new("chat-jump")
        .debug_selector(|| "chat-jump".into())
        .small()
        .icon(IconName::ArrowDown)
        .rounded(px(999.))
        .bg(theme.popover)
        .border_1()
        .border_color(if says.is_some() {
            theme.danger
        } else {
            theme.border
        })
        .shadow_sm()
        .on_click(cx.listener(move |this, _, _, cx| follow(this, cx)));
    match says {
        Some(says) => button.label(says),
        None => button
            .tooltip(t!("chat.jump.end"))
            .accessibility_label(t!("chat.jump.end")),
    }
}

/// Draws the view again once the list, laid out, knows that it is away from its end or no
/// longer is.
pub(super) fn watch_away<H: Host>(
    away: bool,
    is_away: fn(&H) -> bool,
    cx: &mut Context<H>,
) -> impl IntoElement + use<H> {
    let view = cx.weak_entity();
    canvas(
        move |_, window, cx| {
            if matches!(
                view.read_with(cx, |this, _| is_away(this) != away),
                Ok(true)
            ) {
                draw_again(view, window, cx);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
}

/// Draws the view again once its width, given to `set`, is another than `width`, which it was
/// drawn with.
pub(super) fn watch_width<V: 'static>(
    width: Pixels,
    set: fn(&mut V, Pixels),
    cx: &mut Context<V>,
) -> impl IntoElement + use<V> {
    let view = cx.weak_entity();
    canvas(
        move |bounds, window, cx| {
            if bounds.size.width != width {
                let _ = view.update(cx, |this, _| set(this, bounds.size.width));
                draw_again(view, window, cx);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

/// A view changed while it is drawn asks for no frame, so this waits until it is.
fn draw_again<V: 'static>(view: WeakEntity<V>, window: &Window, cx: &mut App) {
    window.defer(cx, move |_, cx| {
        let _ = view.update(cx, |_, cx| cx.notify());
    });
}
