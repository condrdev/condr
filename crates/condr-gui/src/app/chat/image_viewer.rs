//! An image of the conversation as large as the window lets it be (ADR 0115), and the way
//! from it to those beside it.

use super::host::Host;
use super::images::{ShowsImages, image_name};
use crate::widgets::dialogs::ModalDialogs as _;
use condr_core::chat::ChatImage;
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, v_flex,
};
use gpui_kit::*;
use rust_i18n::t;
use std::rc::Rc;
use std::sync::Arc;

pub(super) struct ImageViewer<H> {
    chat: WeakEntity<H>,
    focus: FocusHandle,
    images: Rc<[ChatImage]>,
    /// The one shown.
    at: usize,
    /// It, or why it is not there.
    picture: Result<Arc<RenderImage>, SharedString>,
    /// The next one, on its way here.
    coming: Option<(usize, Task<()>)>,
}

/// The images of a Chat or a group chat, opened.
pub(super) trait OpensImages: Host {
    /// Shows the image `at` of `images` as large as it is, or as the window lets it.
    fn open_images(
        &mut self,
        images: Rc<[ChatImage]>,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picture) = self.large_image(&images[at].id, cx) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let picture = picture.await;
            let _ = this.update_in(cx, |this, window, cx| match picture {
                Ok(picture) => {
                    let chat = cx.weak_entity();
                    let viewer = cx.new(|cx| ImageViewer {
                        chat,
                        focus: cx.focus_handle(),
                        images,
                        at,
                        picture: Ok(picture),
                        coming: None,
                    });
                    show(viewer, window, cx);
                }
                Err(error) => {
                    let _ = this.owner().update(cx, |app, cx| {
                        app.report_error(t!("chat.image.not_shown", reason = error), cx)
                    });
                }
            });
        })
        .detach();
    }
}

impl<H: Host> OpensImages for H {}

fn show<H: Host>(viewer: Entity<ImageViewer<H>>, window: &mut Window, cx: &mut App) {
    let focus = viewer.read(cx).focus.clone();
    window.open_modal(cx, move |dialog, window, cx| {
        let shown = viewer.read(cx);
        let width = shown.size(window).width;
        let (body, closed) = (viewer.clone(), viewer.clone());
        dialog
            .title(shown.title(&viewer, cx))
            .width((width + px(32.)).max(px(320.)))
            // Enter confirms nothing here.
            .on_ok(|_, _, _| false)
            .content(move |content, _, _| content.child(body.clone()))
            .on_close(move |_, window, cx| {
                closed.update(cx, |this, cx| {
                    this.coming = None;
                    if let Ok(picture) = &this.picture {
                        cx.drop_image(Arc::clone(picture), Some(window));
                    }
                })
            })
    });
    focus.focus(window, cx);
}

impl<H: Host> ImageViewer<H> {
    /// Goes on to the next image, or back, and shows the present one until that is here.
    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        // A button takes the keyboard as it is clicked, and the keys lead on from here.
        self.focus.focus(window, cx);
        let from = self.coming.as_ref().map_or(self.at, |(at, _)| *at);
        let to = from.checked_add_signed(by);
        let Some(to) = to.filter(|to| *to < self.images.len()) else {
            return;
        };
        let id = self.images[to].id.clone();
        let picture = self.chat.update(cx, |chat, cx| chat.large_image(&id, cx));
        let Some(picture) = picture.ok().flatten() else {
            return;
        };
        let coming = cx.spawn_in(window, async move |this, cx| {
            let picture = picture.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let picture =
                    picture.map_err(|error| t!("chat.image.not_shown", reason = error).into());
                if let Ok(before) = std::mem::replace(&mut this.picture, picture) {
                    cx.drop_image(before, Some(window));
                }
                (this.at, this.coming) = (to, None);
                cx.notify();
            });
        });
        self.coming = Some((to, coming));
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let by = match &*event.keystroke.key {
            _ if event.keystroke.modifiers.modified() => return,
            "left" => -1,
            "right" => 1,
            _ => return,
        };
        cx.stop_propagation();
        self.step(by, window, cx);
    }

    /// How large the picture is in `window`.
    fn size(&self, window: &Window) -> Size<Pixels> {
        let Ok(picture) = &self.picture else {
            return size(px(320.), px(160.));
        };
        let pixels = picture.size(0);
        let (width, height) = (pixels.width.0 as f32, pixels.height.0 as f32);
        let room = window.viewport_size();
        let scale = (f32::from(room.width) * 0.85 / width)
            .min(f32::from(room.height) * 0.75 / height)
            .min(1. / window.scale_factor());
        size(px(width * scale), px(height * scale))
    }

    /// The image's name, and which of how many it is.
    fn title(&self, this: &Entity<Self>, cx: &App) -> AnyElement {
        let name = div()
            .min_w_0()
            .truncate()
            .child(image_name(&self.images[self.at]));
        let count = self.images.len();
        if count == 1 {
            return name.into_any_element();
        }
        let step = |id: &'static str, icon, says: SharedString, by: isize| {
            let this = this.clone();
            let ends = self.at.checked_add_signed(by).is_none_or(|to| to >= count);
            Button::new(id)
                .debug_selector(move || id.into())
                .ghost()
                .xsmall()
                .icon(icon)
                .disabled(ends)
                .tooltip(says.clone())
                .accessibility_label(says)
                .on_click(move |_, window, cx| {
                    this.update(cx, |this, cx| this.step(by, window, cx))
                })
        };
        h_flex()
            .min_w_0()
            // Clear of what closes the dialog.
            .pr_6()
            .gap_2()
            .child(name)
            .child(
                h_flex()
                    .flex_none()
                    .gap_0p5()
                    .text_sm()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(cx.theme().muted_foreground)
                    .child(step(
                        "chat-image-previous",
                        IconName::ChevronLeft,
                        t!("chat.image.previous").into(),
                        -1,
                    ))
                    .child(
                        div()
                            .debug_selector(|| "chat-image-place".into())
                            .child(format!("{} / {count}", self.at + 1)),
                    )
                    .child(step(
                        "chat-image-next",
                        IconName::ChevronRight,
                        t!("chat.image.next").into(),
                        1,
                    )),
            )
            .into_any_element()
    }
}

impl<H: Host> Render for ImageViewer<H> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = self.size(window);
        let body = match &self.picture {
            Ok(picture) => img(ImageSource::Render(Arc::clone(picture)))
                .debug_selector(|| "chat-image-picture".into())
                .w(size.width)
                .h(size.height)
                .into_any_element(),
            Err(why) => {
                let theme = cx.theme();
                v_flex()
                    .w(size.width)
                    .h(size.height)
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(Icon::new(Glyph::ImageOff).size_6())
                    .child(why.clone())
                    .into_any_element()
            }
        };
        h_flex()
            .id("chat-image-large")
            .debug_selector(|| "chat-image-large".into())
            .role(Role::Image)
            .aria_label(image_name(&self.images[self.at]))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down))
            .w_full()
            .justify_center()
            .child(body)
    }
}
