//! The images of a Chat's messages (ADR 0115): kept here from when one is chosen until its
//! message's Turn has ended, and read from the CLI's record after that.

use super::super::RuntimeState;
use super::super::bootstrap::answer_or_fail;
use super::chat::Chat;
use crate::persistence::{create_private_directory, private_file_options};
use crate::poison::OrAbort;
use base64::Engine as _;
use condr_core::PaneId;
use condr_core::chat::{ChatImage, EntryId, MAX_CHAT_IMAGE_BYTES, MessageId, valid_image_id};
use std::collections::HashSet;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// How long one waits in a draft.
const DRAFT: Duration = Duration::from_secs(24 * 60 * 60);

/// An uploaded image's file; `None` for an id that is no uploaded image's.
pub(super) fn file(directory: &Path, pane: PaneId, id: &str) -> Option<PathBuf> {
    let id: uuid::Uuid = id.parse().ok()?;
    let name = id.hyphenated().to_string();
    Some(directory.join(pane.as_u64().to_string()).join(name))
}

/// Keeps an uploaded image, or says why it cannot be one. It is there whole or not at all.
pub(in crate::server) fn keep(
    directory: &Path,
    pane: PaneId,
    id: &str,
    data: &[u8],
) -> io::Result<()> {
    let refuse = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_owned());
    let path = file(directory, pane, id).ok_or_else(|| refuse("an image's id is a UUID"))?;
    if data.len() > MAX_CHAT_IMAGE_BYTES {
        return Err(refuse("an image is at most 16 MiB"));
    }
    media_type(data).ok_or_else(|| refuse("not a PNG, JPEG, GIF or WebP that opens"))?;
    create_private_directory(path.parent().expect("a Pane's directory"))?;
    let partial = path.with_extension("partial");
    let mut target = private_file_options().truncate(true).open(&partial)?;
    target.write_all(data)?;
    target.sync_all()?;
    drop(target);
    fs::rename(partial, path)
}

/// The images that messages of `pane` named and nothing needs any more.
pub(super) fn drop_files(directory: &Path, pane: PaneId, ids: &[String]) {
    for path in ids.iter().filter_map(|id| file(directory, pane, id)) {
        if let Err(error) = fs::remove_file(&path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!("cannot remove {}: {error}", path.display());
        }
    }
}

/// Starts a draft's time again for the images in `files`: their message leaves the queue.
pub(in crate::server) fn back_in_draft(files: &[PathBuf]) {
    for path in files {
        let opened = fs::File::options().append(true).open(path);
        let _ = opened.and_then(|file| file.set_modified(SystemTime::now()));
    }
}

/// Removes the images that waited a day in a draft, `needed` being those of messages.
pub(super) fn sweep(directory: &Path, needed: &HashSet<PathBuf>, now: SystemTime) {
    let entries = |directory: &Path| fs::read_dir(directory).into_iter().flatten().flatten();
    for pane in entries(directory) {
        for image in entries(&pane.path()) {
            let modified = image.metadata().and_then(|metadata| metadata.modified());
            let age = modified.ok().and_then(|at| now.duration_since(at).ok());
            if !needed.contains(&image.path()) && age.is_some_and(|age| age >= DRAFT) {
                let _ = fs::remove_file(image.path());
            }
        }
        // Only an empty one goes.
        let _ = fs::remove_dir(pane.path());
    }
}

/// An image of the Chat in `pane`: its media type and bytes. `None` once nobody has it.
pub(in crate::server) fn read(
    state: &Mutex<RuntimeState>,
    pane: PaneId,
    id: &str,
) -> io::Result<Option<(String, Vec<u8>)>> {
    let not_found = || io::Error::new(io::ErrorKind::NotFound, "no such Chat");
    if !valid_image_id(id) {
        return Ok(None);
    }
    {
        let state = state.lock().or_abort();
        if state.groups.contains(pane) {
            let path = state.chats.image_file(pane, id);
            drop(state);
            return path.map_or(Ok(None), |path| read_file(&path));
        }
    }
    // One in the conversation is its Entry's by number.
    let entry = id.rsplit_once(':').and_then(|(entry, index)| {
        let index: usize = index.parse().ok()?;
        Some((EntryId::new(entry), index))
    });
    let (path, told, recorded) = {
        let state = state.lock().or_abort();
        let chat = state.chats.chat(pane).ok_or_else(not_found)?;
        let staged = match &entry {
            Some((entry, index)) => chat.staged_image(entry, *index),
            None => Some(id),
        };
        let path = staged.and_then(|id| state.chats.image_file(pane, id));
        let session = chat.recorded_in().map(str::to_owned);
        let recorded = session.zip(entry).map(|(session, (entry, index))| {
            let protocol = state.chats.protocol(chat.agent());
            (protocol, chat.directory().to_owned(), session, entry, index)
        });
        (path, chat.talk.image(id), recorded)
    };
    if let Some(path) = path {
        // Without one its Turn ended just now, so the record has it.
        let read = read_file(&path)?;
        if read.is_some() {
            return Ok(read);
        }
    }
    if let Some(told) = told {
        let bytes = told.source.read()?;
        return Ok(bytes.map(|bytes| (told.mime.clone(), bytes)));
    }
    match recorded {
        Some((Some(protocol), directory, session, entry, index)) => {
            protocol.image(&directory, &session, &entry, index)
        }
        _ => Ok(None),
    }
}

/// An uploaded image; `None` once it is gone.
fn read_file(path: &Path) -> io::Result<Option<(String, Vec<u8>)>> {
    match fs::read(path) {
        Ok(data) => {
            let mime = media_type(&data).unwrap_or("application/octet-stream");
            Ok(Some((mime.into(), data)))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Reads a message's images as its adapter takes them, off the lock, and tells the Chat.
pub(super) fn prepare(
    state: &Arc<Mutex<RuntimeState>>,
    pane: PaneId,
    message: MessageId,
    images: Vec<ChatImage>,
) {
    let read = answer_or_fail(
        || {
            let read = images.iter().map(|image| {
                let name = image.name.as_deref().unwrap_or("an image");
                match read(state, pane, &image.id) {
                    Ok(Some((mime, data))) => {
                        Ok((mime, base64::prelude::BASE64_STANDARD.encode(data)))
                    }
                    Ok(None) => Err(format!("{name} is no longer here")),
                    Err(error) => Err(format!("cannot read {name}: {error}")),
                }
            });
            read.collect::<Result<Vec<_>, String>>()
        },
        Err,
    );
    let mut state = state.lock().or_abort();
    state.with_chat(pane, |chat: &mut Chat| chat.prepared(message, read));
}

/// The media type of what looks like a whole image: its header, a size, and its own end, so
/// a truncated upload or another file by an image's name is refused.
///
/// shortcut: it does not decode the pixels, so one damaged inside passes; decode it if the
/// Server ever carries a decoder for all four.
fn media_type(data: &[u8]) -> Option<&'static str> {
    let u16_be = |at: usize| Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?));
    let u16_le = |at: usize| Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?));
    let u32_be = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let u32_le = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let sized = data.get(12..16)? == b"IHDR" && u32_be(16)? > 0 && u32_be(20)? > 0;
        let mut at = 8;
        while data.get(at + 4..at + 8)? != b"IEND" {
            at = at.checked_add(u32_be(at)? as usize)?.checked_add(12)?;
        }
        return (sized && data.len() >= at + 12).then_some("image/png");
    }
    if data.starts_with(b"\xff\xd8\xff") {
        let mut at = 2;
        loop {
            let marker = *data.get(at + 1)?;
            if data[at] != 0xff {
                return None;
            }
            match marker {
                // A frame's header: its height and width.
                0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                    let sized = u16_be(at + 5)? > 0 && u16_be(at + 7)? > 0;
                    let ends = data[at..].windows(2).any(|pair| pair == b"\xff\xd9");
                    return (sized && ends).then_some("image/jpeg");
                }
                0xff => at += 1,
                _ => at = at.checked_add(2 + usize::from(u16_be(at + 2)?))?,
            }
        }
    }
    if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        let sized = u16_le(6)? > 0 && u16_le(8)? > 0;
        return (sized && data.last() == Some(&b';')).then_some("image/gif");
    }
    if data.starts_with(b"RIFF") && data.get(8..15)? == b"WEBPVP8" {
        let whole = data.len() - 8 >= u32_le(4)? as usize;
        return whole.then_some("image/webp");
    }
    None
}

#[cfg(test)]
pub(in crate::server) const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\
      \0\0\0\0IEND\xaeB`\x82";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_cut_short_or_no_image_is_refused() {
        let jpeg: &[u8] =
            b"\xff\xd8\xff\xe0\0\x04ab\xff\xc0\0\x0b\x08\0\x01\0\x01\x01\0\0\0\xff\xd9";
        let gif: &[u8] = b"GIF89a\x01\0\x01\0\0\0\0;";
        let webp: &[u8] = b"RIFF\x0c\0\0\0WEBPVP8L\0\0\0\0";
        for (whole, name) in [
            (PNG, "image/png"),
            (jpeg, "image/jpeg"),
            (gif, "image/gif"),
            (webp, "image/webp"),
        ] {
            assert_eq!(media_type(whole), Some(name));
            for cut in 0..whole.len() - 1 {
                assert_eq!(media_type(&whole[..cut]), None, "{name} cut at {cut}");
            }
        }
        assert_eq!(
            media_type(b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
            None
        );
    }

    #[test]
    fn a_draft_loses_its_image_after_a_day_and_a_message_does_not() {
        let unique = crate::test_support::unique_suffix();
        let root = std::env::temp_dir().join(format!("condr-chat-images-{unique}"));
        let pane = PaneId::from_u64(1);
        let ids = [1, 2].map(|id| uuid::Uuid::from_u128(id).to_string());
        for id in &ids {
            keep(&root, pane, id, PNG).unwrap();
        }
        let path = |id: &String| file(&root, pane, id).unwrap();
        let needed = HashSet::from([path(&ids[1])]);
        let now = SystemTime::now();
        sweep(&root, &needed, now);
        assert!(path(&ids[0]).exists());
        sweep(&root, &needed, now + DRAFT + Duration::from_secs(60));
        assert!(!path(&ids[0]).exists());
        assert!(path(&ids[1]).exists());
        assert!(keep(&root, pane, "../../etc", PNG).is_err());
        assert!(keep(&root, pane, &ids[0], b"text").is_err());
        let _ = fs::remove_dir_all(root);
    }
}
