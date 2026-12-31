//! A Chat's images (ADR 0115): the ones in its messages and tool calls, fetched by id over the
//! Device's Stream link as a terminal's are and drawn small until one is opened, and the ones
//! chosen for a message, which are opened here first, since both CLIs take a broken one
//! silently, and turned into PNG where the CLI would not take the format.

use super::view::ChatView;
use crate::app::terminal_images::{ImageLink, drawable};
use crate::widgets::dialogs::ModalDialogs as _;
use crate::widgets::spinner::spinner;
use condr_core::PaneId;
use condr_core::chat::{ChatImage, MAX_CHAT_IMAGE_BYTES};
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex};
use gpui_kit::*;
use rust_i18n::t;
use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::sync::Arc;

/// Images fetched for one Chat at once.
const FETCHES: usize = 4;
/// The longer side of the picture kept for a chip.
const THUMB: u32 = 128;
/// The files kept to open without fetching them again; the oldest go first.
const MAX_KEPT_BYTES: usize = 64 * 1024 * 1024;

/// The pictures here, by the images' ids.
#[derive(Default)]
pub(super) struct ChatImages {
    thumbs: HashMap<String, Thumb>,
    files: VecDeque<(String, Arc<Vec<u8>>)>,
}

enum Thumb {
    Loading,
    Here(Arc<RenderImage>),
    Failed,
}

impl ChatImages {
    pub(super) fn put(&mut self, id: String, file: Arc<Vec<u8>>, thumb: Arc<RenderImage>) {
        self.thumbs.insert(id.clone(), Thumb::Here(thumb));
        self.keep(id, file);
    }

    fn keep(&mut self, id: String, file: Arc<Vec<u8>>) {
        self.files.retain(|(kept, _)| *kept != id);
        self.files.push_back((id, file));
        let mut bytes: usize = self.files.iter().map(|(_, file)| file.len()).sum();
        while bytes > MAX_KEPT_BYTES
            && let Some((_, oldest)) = self.files.pop_front()
        {
            bytes -= oldest.len();
        }
    }

    fn file(&self, id: &str) -> Option<Arc<Vec<u8>>> {
        self.files
            .iter()
            .find(|(kept, _)| kept == id)
            .map(|(_, file)| Arc::clone(file))
    }

    /// The Device did not give `id`. An image just chosen is asked for while it is still being
    /// read, so its picture may have come from this machine since, and stays.
    fn fetch_failed(&mut self, id: &str) {
        if let Some(thumb @ Thumb::Loading) = self.thumbs.get_mut(id) {
            *thumb = Thumb::Failed;
        }
    }

    pub(super) fn has_failed(&self, id: &str) -> bool {
        matches!(self.thumbs.get(id), Some(Thumb::Failed))
    }

    /// What did not come is asked for again on the next connection.
    pub(super) fn disconnected(&mut self) {
        self.thumbs
            .retain(|_, thumb| matches!(thumb, Thumb::Here(_)));
    }

    /// Gives the pictures back to the windows that drew them.
    pub(super) fn release(&mut self, cx: &mut App) {
        for (_, thumb) in self.thumbs.drain() {
            if let Thumb::Here(image) = thumb {
                cx.drop_image(image, None);
            }
        }
    }
}

/// An image as a Chat's CLI takes it.
pub(super) struct Prepared {
    pub(super) mime: &'static str,
    pub(super) file: Vec<u8>,
    pub(super) thumb: Arc<RenderImage>,
}

#[derive(Debug, PartialEq)]
pub(super) enum Refused {
    /// It cannot be opened.
    Unreadable,
    TooLarge,
}

/// Opens `file` whole, and turns it into PNG unless it is one of the four formats both CLIs
/// take.
pub(super) fn prepare(file: Vec<u8>) -> Result<Prepared, Refused> {
    use image::ImageFormat;
    let format = image::guess_format(&file).map_err(|_| Refused::Unreadable)?;
    let picture =
        image::load_from_memory_with_format(&file, format).map_err(|_| Refused::Unreadable)?;
    let (mime, file) = match format {
        ImageFormat::Png => ("image/png", file),
        ImageFormat::Jpeg => ("image/jpeg", file),
        ImageFormat::Gif => ("image/gif", file),
        ImageFormat::WebP => ("image/webp", file),
        _ => {
            let mut png = Vec::new();
            picture
                .to_rgba8()
                .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
                .map_err(|_| Refused::Unreadable)?;
            ("image/png", png)
        }
    };
    if file.len() > MAX_CHAT_IMAGE_BYTES {
        return Err(Refused::TooLarge);
    }
    Ok(Prepared {
        mime,
        file,
        thumb: thumb(&picture),
    })
}

fn thumb(picture: &image::DynamicImage) -> Arc<RenderImage> {
    drawable(picture.thumbnail(THUMB, THUMB).into_rgba8())
}

fn fetch(link: &ImageLink, pane: PaneId, id: &str) -> Result<Vec<u8>, String> {
    condr_client::fetch_chat_image(link.open()?, pane, id.to_owned())
        .map_err(|failure| failure.detail)
}

impl ChatView {
    /// The way to the Device's images; `None` while it is not connected.
    pub(super) fn image_link(&self, cx: &mut Context<Self>) -> Option<ImageLink> {
        let key = self.key;
        self.owner
            .update(cx, |app, cx| app.image_link(key, cx))
            .ok()
            .flatten()
    }

    /// The picture for `id`'s chip, fetched the first time it is drawn.
    pub(super) fn thumb(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        match self.images.thumbs.get(id) {
            Some(Thumb::Here(image)) => return Some(Arc::clone(image)),
            Some(_) => return None,
            None => {}
        }
        let loading = self
            .images
            .thumbs
            .values()
            .filter(|thumb| matches!(thumb, Thumb::Loading))
            .count();
        // The next one is drawn, and asked for, as one of these arrives.
        if loading >= FETCHES {
            return None;
        }
        let link = self.image_link(cx)?;
        let (pane, id) = (self.pane, id.to_owned());
        self.images.thumbs.insert(id.clone(), Thumb::Loading);
        cx.spawn(async move |this, cx| {
            let asked = id.clone();
            let fetched = cx
                .background_spawn(async move {
                    let file = fetch(&link, pane, &asked)?;
                    let picture =
                        image::load_from_memory(&file).map_err(|error| error.to_string())?;
                    Ok::<_, String>((Arc::new(file), thumb(&picture)))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match fetched {
                    Ok((file, thumb)) => this.images.put(id, file, thumb),
                    Err(error) => {
                        tracing::debug!("a Chat's image cannot be shown: {error}");
                        this.images.fetch_failed(&id);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        None
    }

    /// The picture of `id`, small, or what stands for it.
    pub(super) fn image_thumb(&mut self, id: &str, cx: &mut Context<Self>) -> AnyElement {
        let picture = self.thumb(id, cx);
        let theme = cx.theme();
        let base = h_flex()
            .flex_none()
            .w(px(28.))
            .h(px(20.))
            .justify_center()
            .rounded(px(3.))
            .bg(theme.muted);
        match picture {
            Some(picture) => base
                .debug_selector(|| "chat-thumb".into())
                .child(
                    img(ImageSource::Render(picture))
                        .size_full()
                        .rounded(px(3.))
                        .object_fit(ObjectFit::Cover),
                )
                .into_any_element(),
            None if self.images.has_failed(id) => base
                .child(
                    Icon::new(Glyph::ImageOff)
                        .size_3()
                        .text_color(theme.muted_foreground),
                )
                .into_any_element(),
            None => base
                .child(spinner(theme.muted_foreground).size_3())
                .into_any_element(),
        }
    }

    /// An image of a message or a tool call, which a click opens large.
    pub(super) fn image_chip(&mut self, image: &ChatImage, cx: &mut Context<Self>) -> AnyElement {
        let picture = self.image_thumb(&image.id, cx);
        let theme = cx.theme();
        let hover = theme.list_hover;
        let name = image_name(image);
        let id = image.id.clone();
        h_flex()
            .id(SharedString::from(format!("chat-image-{}", image.id)))
            .debug_selector(|| "chat-image".into())
            .role(Role::Button)
            .aria_label(name.clone())
            .min_w_0()
            .gap_1p5()
            .p_1()
            .pr_2()
            .border_1()
            .border_color(theme.border)
            .rounded(theme.radius)
            .text_xs()
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .child(picture)
            .child(div().min_w_0().truncate().child(name.clone()))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_image(id.clone(), name.clone(), window, cx)
            }))
            .into_any_element()
    }

    /// Shows the image `id` as large as it is, or as the window lets it.
    pub(super) fn open_image(
        &mut self,
        id: String,
        name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kept = self.images.file(&id);
        let link = match &kept {
            Some(_) => None,
            None => match self.image_link(cx) {
                Some(link) => Some(link),
                None => return,
            },
        };
        let pane = self.pane;
        cx.spawn_in(window, async move |this, cx| {
            let asked = id.clone();
            let opened = cx
                .background_spawn(async move {
                    let file = match (kept, link) {
                        (Some(file), _) => file,
                        (None, Some(link)) => Arc::new(fetch(&link, pane, &asked)?),
                        (None, None) => return Err(String::new()),
                    };
                    let picture =
                        image::load_from_memory(&file).map_err(|error| error.to_string())?;
                    Ok((file, drawable(picture.into_rgba8())))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match opened {
                Ok((file, picture)) => {
                    this.images.keep(id, file);
                    show_large(name, picture, window, cx);
                }
                Err(error) => {
                    let _ = this.owner.update(cx, |app, cx| {
                        app.report_error(t!("chat.image.not_shown", reason = error), cx)
                    });
                }
            });
        })
        .detach();
    }
}

pub(super) fn image_name(image: &ChatImage) -> SharedString {
    image
        .name
        .clone()
        .filter(|name| !name.is_empty())
        .map_or_else(|| t!("chat.image.unnamed").into(), SharedString::from)
}

fn show_large(name: SharedString, picture: Arc<RenderImage>, window: &mut Window, cx: &mut App) {
    window.open_modal(cx, move |dialog, window, _| {
        let pixels = picture.size(0);
        let (width, height) = (pixels.width.0 as f32, pixels.height.0 as f32);
        let room = window.viewport_size();
        let scale = (f32::from(room.width) * 0.85 / width)
            .min(f32::from(room.height) * 0.75 / height)
            .min(1. / window.scale_factor());
        let (width, height) = (px(width * scale), px(height * scale));
        let shown = Arc::clone(&picture);
        dialog
            .title(name.clone())
            .width((width + px(32.)).max(px(320.)))
            .content(move |body, _, _| {
                body.child(
                    h_flex()
                        .debug_selector(|| "chat-image-large".into())
                        .w_full()
                        .justify_center()
                        .child(
                            img(ImageSource::Render(Arc::clone(&shown)))
                                .w(width)
                                .h(height),
                        ),
                )
            })
            .on_close({
                let picture = Arc::clone(&picture);
                move |_, window, cx| cx.drop_image(Arc::clone(&picture), Some(window))
            })
    });
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would shadow the standard one.
    use super::{ChatImages, MAX_KEPT_BYTES, Refused, Thumb, prepare};
    use image::{ImageFormat, RgbaImage};
    use std::io::Cursor;
    use std::sync::Arc;

    fn file(format: ImageFormat) -> Vec<u8> {
        let mut file = Vec::new();
        image::DynamicImage::from(RgbaImage::from_pixel(8, 4, image::Rgba([10, 20, 30, 255])))
            .into_rgb8()
            .write_to(&mut Cursor::new(&mut file), format)
            .unwrap();
        file
    }

    #[test]
    fn a_format_the_clis_do_not_take_becomes_png_and_the_rest_stay_as_they_are() {
        for (format, mime) in [
            (ImageFormat::Png, "image/png"),
            (ImageFormat::Jpeg, "image/jpeg"),
            (ImageFormat::WebP, "image/webp"),
        ] {
            let given = file(format);
            let prepared = prepare(given.clone()).ok().unwrap();
            assert_eq!((prepared.mime, prepared.file), (mime, given));
        }
        for format in [ImageFormat::Bmp, ImageFormat::Tiff] {
            let prepared = prepare(file(format)).ok().unwrap();
            assert_eq!(prepared.mime, "image/png");
            let picture =
                image::load_from_memory_with_format(&prepared.file, ImageFormat::Png).unwrap();
            assert_eq!((picture.width(), picture.height()), (8, 4));
        }
    }

    #[test]
    fn an_image_that_cannot_be_opened_whole_is_refused() {
        assert_eq!(
            prepare(b"not an image".to_vec()).err(),
            Some(Refused::Unreadable)
        );
        let mut cut = file(ImageFormat::Png);
        cut.truncate(cut.len() / 2);
        assert_eq!(prepare(cut).err(), Some(Refused::Unreadable));
    }

    #[test]
    fn a_fetch_that_fails_late_leaves_the_picture_that_came_meanwhile() {
        let mut images = ChatImages::default();
        for id in ["pasted", "gone"] {
            images.thumbs.insert(id.into(), Thumb::Loading);
        }
        let prepared = prepare(file(ImageFormat::Png)).ok().unwrap();
        images.put("pasted".into(), Arc::new(prepared.file), prepared.thumb);
        for id in ["pasted", "gone"] {
            images.fetch_failed(id);
        }
        assert!(!images.has_failed("pasted"));
        assert!(images.has_failed("gone"));
    }

    #[test]
    fn the_oldest_files_go_once_too_much_is_kept() {
        let mut images = ChatImages::default();
        for id in ["a", "b", "c"] {
            images.keep(id.into(), Arc::new(vec![0; MAX_KEPT_BYTES / 2]));
        }
        assert!(images.file("a").is_none());
        assert!(images.file("b").is_some() && images.file("c").is_some());
    }
}
