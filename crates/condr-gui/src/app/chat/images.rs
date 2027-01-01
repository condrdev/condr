//! A Chat's images (ADR 0115): the ones in its messages and tool calls, fetched by id over the
//! Device's Stream link as a terminal's are and kept small while they are drawn, and the ones
//! chosen for a message, which are opened here first, since both CLIs take a broken one
//! silently, and turned into PNG where the CLI would not take the format.

use super::host::Host;
use crate::app::terminal_images::{ImageLink, drawable};
use condr_core::PaneId;
use condr_core::chat::{ChatImage, MAX_CHAT_IMAGE_BYTES};
use gpui_kit::*;
use rust_i18n::t;
use std::collections::{HashMap, VecDeque};
use std::io::Cursor;
use std::sync::Arc;

/// Images fetched for one Chat at once.
const FETCHES: usize = 4;
/// The most a kept picture is wide and high: a thumbnail's sides at twice the scale.
const THUMB: (u32, u32) = (352, 224);
/// The pictures kept, several windows full of them; those drawn longest ago go first.
const MAX_THUMB_BYTES: usize = 64 * 1024 * 1024;
/// The files kept to open without fetching them again; the oldest go first.
const MAX_KEPT_BYTES: usize = 64 * 1024 * 1024;

/// The pictures here, by the images' ids.
#[derive(Default)]
pub(super) struct ChatImages {
    thumbs: HashMap<String, Thumb>,
    files: VecDeque<(String, Arc<Vec<u8>>)>,
    /// Counts what is drawn, so that the pictures have an order.
    drawn: u64,
}

enum Thumb {
    Loading,
    Here {
        picture: Arc<RenderImage>,
        drawn: u64,
    },
    Failed,
}

impl ChatImages {
    pub(super) fn put(
        &mut self,
        id: String,
        file: Arc<Vec<u8>>,
        picture: Arc<RenderImage>,
        cx: &mut App,
    ) {
        self.drawn += 1;
        let drawn = self.drawn;
        let before = self
            .thumbs
            .insert(id.clone(), Thumb::Here { picture, drawn });
        if let Some(Thumb::Here { picture, .. }) = before {
            cx.drop_image(picture, None);
        }
        for picture in self.shrink(MAX_THUMB_BYTES) {
            cx.drop_image(picture, None);
        }
        self.keep(id, file);
    }

    /// Lets go of the pictures drawn longest ago until those left take no more than `most`.
    fn shrink(&mut self, most: usize) -> Vec<Arc<RenderImage>> {
        let mut here: Vec<(u64, usize, String)> = self
            .thumbs
            .iter()
            .filter_map(|(id, thumb)| match thumb {
                Thumb::Here { picture, drawn } => {
                    let bytes = picture.as_bytes(0).map_or(0, <[u8]>::len);
                    Some((*drawn, bytes, id.clone()))
                }
                _ => None,
            })
            .collect();
        let mut bytes: usize = here.iter().map(|(_, bytes, _)| bytes).sum();
        here.sort_unstable();
        let mut gone = Vec::new();
        for (_, size, id) in here {
            if bytes <= most {
                break;
            }
            bytes -= size;
            if let Some(Thumb::Here { picture, .. }) = self.thumbs.remove(&id) {
                gone.push(picture);
            }
        }
        gone
    }

    pub(super) fn keep(&mut self, id: String, file: Arc<Vec<u8>>) {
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
            .retain(|_, thumb| matches!(thumb, Thumb::Here { .. }));
    }

    /// Gives the pictures back to the windows that drew them.
    pub(super) fn release(&mut self, cx: &mut App) {
        for (_, thumb) in self.thumbs.drain() {
            if let Thumb::Here { picture, .. } = thumb {
                cx.drop_image(picture, None);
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

/// `picture` as a thumbnail has it, a small one as it is.
fn thumb(picture: &image::DynamicImage) -> Arc<RenderImage> {
    let (width, height) = THUMB;
    drawable(if picture.width() <= width && picture.height() <= height {
        picture.to_rgba8()
    } else {
        picture.thumbnail(width, height).into_rgba8()
    })
}

fn fetch(link: &ImageLink, pane: PaneId, id: &str) -> Result<Vec<u8>, String> {
    condr_client::fetch_chat_image(link.open()?, pane, id.to_owned())
        .map_err(|failure| failure.detail)
}

fn decode(file: &[u8]) -> Result<image::DynamicImage, String> {
    image::load_from_memory(file).map_err(|error| error.to_string())
}

/// Has an image's file, or waits for the Device to send it.
type GetFile = Box<dyn FnOnce() -> Result<Arc<Vec<u8>>, String> + Send>;

/// The pictures as a Chat and a group chat draw them.
pub(super) trait ShowsImages: Host {
    /// The way to the Device's images; `None` while it is not connected.
    fn image_link(&self, cx: &mut Context<Self>) -> Option<ImageLink> {
        let key = self.key();
        self.owner()
            .update(cx, |app, cx| app.image_link(key, cx))
            .ok()
            .flatten()
    }

    /// What gives the file of the image `id`, and waits for the Device if it is not here;
    /// `None` while that is not connected.
    fn image_file(&self, id: &str, cx: &mut Context<Self>) -> Option<GetFile> {
        let here = match self.images().file(id) {
            Some(file) => Ok(file),
            None => Err(self.image_link(cx)?),
        };
        let (pane, id) = (self.pane(), id.to_owned());
        Some(Box::new(move || {
            here.or_else(|link| fetch(&link, pane, &id).map(Arc::new))
        }))
    }

    /// The small picture of `id`, fetched when it is drawn and not here.
    fn thumb(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        let images = self.images_mut();
        images.drawn += 1;
        let now = images.drawn;
        match images.thumbs.get_mut(id) {
            Some(Thumb::Here { picture, drawn }) => {
                *drawn = now;
                return Some(Arc::clone(picture));
            }
            Some(_) => return None,
            None => {}
        }
        let loading = images
            .thumbs
            .values()
            .filter(|thumb| matches!(thumb, Thumb::Loading))
            .count();
        // The next one is drawn, and asked for, as one of these arrives.
        if loading >= FETCHES {
            return None;
        }
        let file = self.image_file(id, cx)?;
        let id = id.to_owned();
        self.images_mut().thumbs.insert(id.clone(), Thumb::Loading);
        cx.spawn(async move |this, cx| {
            let fetched = cx
                .background_spawn(async move {
                    let file = file()?;
                    let picture = thumb(&decode(&file)?);
                    Ok::<_, String>((file, picture))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match fetched {
                    Ok((file, picture)) => this.images_mut().put(id, file, picture, cx),
                    Err(error) => {
                        tracing::debug!("a Chat's image cannot be shown: {error}");
                        this.images_mut().fetch_failed(&id);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        None
    }

    /// The picture of `id` at its own size, or why there is none; `None` while its Device is
    /// not connected.
    fn large_image(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<Arc<RenderImage>, String>>> {
        let file = self.image_file(id, cx)?;
        let id = id.to_owned();
        Some(cx.spawn(async move |this, cx| {
            let (file, picture) = cx
                .background_spawn(async move {
                    let file = file()?;
                    let picture = drawable(decode(&file)?.into_rgba8());
                    Ok::<_, String>((file, picture))
                })
                .await?;
            let _ = this.update(cx, |this, _| this.images_mut().keep(id, file));
            Ok(picture)
        }))
    }
}

impl<H: Host> ShowsImages for H {}

pub(super) fn image_name(image: &ChatImage) -> SharedString {
    image
        .name
        .clone()
        .filter(|name| !name.is_empty())
        .map_or_else(|| t!("chat.image.unnamed").into(), SharedString::from)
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
        let picture = super::drawable(RgbaImage::new(8, 4));
        let here = Thumb::Here { picture, drawn: 1 };
        images.thumbs.insert("pasted".into(), here);
        for id in ["pasted", "gone"] {
            images.fetch_failed(id);
        }
        assert!(!images.has_failed("pasted"));
        assert!(images.has_failed("gone"));
    }

    #[test]
    fn the_pictures_drawn_longest_ago_go_first() {
        let picture = || super::drawable(RgbaImage::new(8, 4));
        let bytes = 8 * 4 * 4;
        let mut images = ChatImages::default();
        for (id, drawn) in [("a", 3), ("b", 1), ("c", 2)] {
            let picture = picture();
            let here = Thumb::Here { picture, drawn };
            images.thumbs.insert(id.into(), here);
        }
        images.thumbs.insert("d".into(), Thumb::Loading);
        assert!(images.shrink(3 * bytes).is_empty());
        assert_eq!(images.shrink(bytes).len(), 2);
        let mut left: Vec<_> = images.thumbs.keys().map(String::as_str).collect();
        left.sort_unstable();
        assert_eq!(left, ["a", "d"]);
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
