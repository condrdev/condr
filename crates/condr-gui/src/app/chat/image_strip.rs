//! The images of a row in the conversation as thumbnails (ADR 0115): in one line, which the
//! person may open for the rest of them.

use super::folds::Fold;
use super::host::Host;
use super::image_viewer::OpensImages as _;
use super::images::{ShowsImages as _, image_name};
use super::reveal::Reveal;
use super::view::ChatView;
use crate::widgets::spinner::spinner;
use condr_core::chat::ChatImage;
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::rc::Rc;

/// A thumbnail's height, in rems. It never changes, so what stands below stays where it is
/// as the pictures arrive.
const HEIGHT: f32 = 7.;
/// The least and the most one is wide, between which it follows its picture.
const NARROWEST: f32 = 3.;
const WIDEST: f32 = 11.;
const GAP: f32 = 0.375;
/// The most in the line there is at first.
const MOST: usize = 4;

/// What a thumbnail does besides showing its picture.
struct More {
    fold: Fold,
    /// How many are not shown.
    count: usize,
}

impl ChatView {
    /// `images` as thumbnails that are at most `room` rems wide together, at the right where
    /// a message is. `key` is the row's.
    pub(super) fn image_strip(
        &mut self,
        key: &str,
        images: Vec<ChatImage>,
        room: f32,
        at_right: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if images.is_empty() {
            return None;
        }
        let images: Rc<[ChatImage]> = images.into();
        let fit = fit(room).min(images.len());
        let fold = Fold::Images(key.to_owned());
        let open = self.folds.open(&fold, false);
        let shown = self.folds.shown(&fold, open);
        let count = images.len() - fit;
        let line = || {
            h_flex()
                .w_full()
                .min_w_0()
                .gap(rems(GAP))
                .when(at_right, |this| this.justify_end())
        };
        let first: Vec<AnyElement> = (0..fit)
            .map(|at| {
                let more = (count > 0 && !open && at + 1 == fit).then(|| More {
                    fold: fold.clone(),
                    count,
                });
                self.thumbnail(&images, at, more, cx)
            })
            .collect();
        let rest = (count > 0 && shown > 0.).then(|| {
            let rest: Vec<AnyElement> = (fit..images.len())
                .map(|at| self.thumbnail(&images, at, None, cx))
                .collect();
            let less = self.less(fold, cx);
            let id = SharedString::from(format!("chat-images-{key}"));
            let rest = line().flex_wrap().pt(rems(GAP)).children(rest).child(less);
            Reveal::new(id, shown, rest)
        });
        Some(
            v_flex()
                .debug_selector(|| "chat-images".into())
                .w_full()
                .min_w_0()
                .child(line().children(first))
                .children(rest)
                .into_any_element(),
        )
    }

    /// The image `at` of `images`, which a click opens large, or with `more` the rest of them.
    fn thumbnail(
        &mut self,
        images: &Rc<[ChatImage]>,
        at: usize,
        more: Option<More>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(More { fold, count }) = more else {
            return self.image_tile(images, at, cx);
        };
        let says = match count {
            1 => t!("chat.image.more.one", count = 1).into(),
            _ => t!("chat.image.more.other", count = count).into(),
        };
        let tile = self.picture_tile(&images[at], says, true, cx).child(
            h_flex()
                .debug_selector(|| "chat-images-more".into())
                .absolute()
                .inset_0()
                .justify_center()
                .rounded(cx.theme().radius)
                .bg(black().opacity(0.6))
                .text_color(white())
                .text_size(rems(1.125))
                .child(format!("+{count}")),
        );
        self.opens(tile, fold, true, cx)
    }

    /// What closes the line again, after the last of the images.
    fn less(&self, fold: Fold, cx: &mut Context<Self>) -> AnyElement {
        let tile = tile("less", NARROWEST, t!("chat.image.less").into(), cx)
            .debug_selector(|| "chat-images-less".into())
            .child(
                Icon::new(IconName::ChevronUp)
                    .size_4()
                    .text_color(cx.theme().muted_foreground),
            );
        self.opens(tile, fold, false, cx)
    }

    fn opens(
        &self,
        tile: Stateful<Div>,
        fold: Fold,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hover = cx.theme().ring;
        tile.role(Role::Button)
            .aria_expanded(!open)
            .cursor_pointer()
            .hover(move |style| style.border_color(hover))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(fold.clone(), open, cx)))
            .into_any_element()
    }
}

/// A single image of a conversation, in a Chat or a group chat.
pub(super) trait DrawsImages: Host {
    /// The image `at` of `images`, which a click opens large.
    fn image_tile(
        &mut self,
        images: &Rc<[ChatImage]>,
        at: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let image = &images[at];
        let tile = self.picture_tile(image, image_name(image), false, cx);
        if self.images().has_failed(&image.id) {
            return tile.into_any_element();
        }
        let hover = cx.theme().ring;
        let images = Rc::clone(images);
        tile.role(Role::Button)
            .cursor_pointer()
            .hover(move |style| style.border_color(hover))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_images(Rc::clone(&images), at, window, cx)
            }))
            .into_any_element()
    }

    /// The picture of `image` in its place, which something else covers where it is `covered`.
    fn picture_tile(
        &mut self,
        image: &ChatImage,
        says: SharedString,
        covered: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let picture = self.thumb(&image.id, cx);
        let gone = self.images().has_failed(&image.id);
        let theme = cx.theme();
        let width = match &picture {
            Some(picture) => width_of(picture),
            None if gone => HEIGHT,
            None => WIDEST,
        };
        tile(&image.id, width, says, cx)
            .debug_selector(|| "chat-image".into())
            .map(|this| match picture {
                Some(picture) => this.child(
                    img(ImageSource::Render(picture))
                        .debug_selector(|| "chat-thumb".into())
                        .size_full()
                        .rounded(theme.radius)
                        .object_fit(ObjectFit::ScaleDown),
                ),
                // What says how many more there are stands in its place.
                None if gone && covered => this,
                None if gone => this.child(
                    div().debug_selector(|| "chat-image-gone".into()).child(
                        Icon::new(Glyph::ImageOff)
                            .size_4()
                            .text_color(theme.muted_foreground),
                    ),
                ),
                None => this.child(spinner(theme.muted_foreground).size_4()),
            })
    }
}

impl<H: Host> DrawsImages for H {}

/// How many of the widest go into `room`.
fn fit(room: f32) -> usize {
    (((room + GAP) / (WIDEST + GAP)) as usize).clamp(1, MOST)
}

/// As wide as `picture` is at a thumbnail's height.
fn width_of(picture: &RenderImage) -> f32 {
    let size = picture.size(0);
    let ratio = size.width.0 as f32 / size.height.0.max(1) as f32;
    (HEIGHT * ratio).clamp(NARROWEST, WIDEST)
}

fn tile(id: &str, width: f32, says: SharedString, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    h_flex()
        .id(SharedString::from(format!("chat-image-{id}")))
        .aria_label(says.clone())
        .tooltip(move |window, cx| Tooltip::new(says.clone()).build(window, cx))
        .relative()
        .flex_none()
        .justify_center()
        .h(rems(HEIGHT))
        .w(rems(width))
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius)
        .bg(theme.muted)
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn a_line_has_what_its_room_takes_and_four_at_most() {
        // The whole column, a step's in it, a message's, and Panes ever narrower.
        let rooms = [47., 45.5, 38.5, 24., 12., 5.];
        assert_eq!(rooms.map(fit), [4, 4, 3, 2, 1, 1]);
        assert_eq!(fit(200.), 4);
    }
}
