//! What is written to a Chat (ADR 0115): a text that grows, with files and `@` references as
//! pieces in it, images above it and a row of buttons below. While a Turn runs Enter steers and
//! Cmd/Ctrl+Enter queues, or the other way round, and the button interrupts until something is
//! written; while a permission request or a plan waits what is sent answers that. Sending takes
//! only what was sent.

use super::back::Edit;
use super::completion::{Completes as _, Completion};
use super::device::actor;
use super::host::Host;
use super::image_viewer::OpensImages as _;
use super::images::{Refused, ShowsImages as _, prepare};
use super::pickers::{Adds as _, Menu};
use super::view::ChatView;
use crate::app::FocusChat;
use crate::app::keymap::key_from_here;
use condr_core::chat::{
    ChatImage, EntryContent, EntryId, MAX_PASTED_TEXT_BYTES, MessagePart, RequestAnswer,
    RequestKind, Sender, plain_text,
};
use condr_core::group::mentions;
use condr_core::protocol::ChatRequest;
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::attachment::{Attachment, AttachmentMedia, AttachmentStatus};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{
    Enter, Escape, IndentInline, InlineToken, InputContent, InputEvent, MoveDown, MoveRight,
    MoveUp, Textarea, TextareaState,
};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use std::borrow::Cow;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

/// The corners of the cards that take the composer's place.
pub(super) const FRAME_RADIUS: Pixels = px(10.);

/// The lines there is room for while less is written.
const MIN_LINES: usize = 2;
/// The most lines the composer grows to before it scrolls.
const MAX_LINES: usize = 12;
/// A file past this is not read to see whether it is an image that can be sent.
const MAX_READ_BYTES: u64 = 128 * 1024 * 1024;

/// What Enter does with a message while the Agent works; Cmd/Ctrl+Enter does the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum DefaultSend {
    #[default]
    Steer,
    Queue,
}

impl DefaultSend {
    pub(in crate::app) const ALL: [Self; 2] = [Self::Steer, Self::Queue];

    /// As `[client] default_send` writes it.
    pub(in crate::app) fn as_str(self) -> &'static str {
        match self {
            Self::Steer => "steer",
            Self::Queue => "queue",
        }
    }

    pub(in crate::app) fn from_str(value: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|send| send.as_str() == value)
            .unwrap_or_default()
    }

    pub(in crate::app) fn label(self) -> Cow<'static, str> {
        match self {
            Self::Steer => t!("settings.default_send.steer"),
            Self::Queue => t!("settings.default_send.queue"),
        }
    }
}

pub(super) struct Composer {
    pub(super) input: Entity<TextareaState>,
    pub(super) images: Vec<Attached>,
    /// Long pasted texts on their way into a file, which sending waits for.
    pasting: usize,
    /// Messages to put back, once a window is at hand.
    back: Vec<Vec<MessagePart>>,
    /// A message to write anew, as well.
    pub(super) to_edit: Option<(EntryId, Vec<MessagePart>)>,
    /// The message being written anew.
    pub(super) edit: Option<Edit>,
    /// When `Esc` was last pressed with nothing else for it to do.
    pub(super) escaped: Option<Instant>,
    /// Files to name where the cursor is, as well.
    files: Vec<String>,
    placeholder: SharedString,
    pub(super) completion: Option<Completion>,
    pub(super) menu: Option<Menu>,
    /// The earlier message `Up` has put here, counted from the last, until it is changed.
    recalled: Option<usize>,
    _input: Subscription,
}

/// All that was written, its images as far as they have got.
pub(super) struct Written {
    text: InputContent,
    images: Vec<Attached>,
}

impl Written {
    /// As it would be sent, images first.
    fn parts(&self) -> Vec<MessagePart> {
        let read = |attached: &&Attached| !matches!(attached.state, Upload::Reading);
        let images = self.images.iter().filter(read);
        let images = images.map(|attached| MessagePart::Image(attached.image.clone()));
        images.chain(parts(&self.text)).collect()
    }
}

/// An image chosen for the message.
pub(super) struct Attached {
    image: ChatImage,
    state: Upload,
}

enum Upload {
    /// Being read and checked.
    Reading,
    /// To go to the Device once it is connected.
    Waiting(Arc<Vec<u8>>),
    Going,
    There,
    Failed(Arc<Vec<u8>>, SharedString),
}

/// What an image is made from.
pub(super) enum Picture {
    File(PathBuf),
    Pasted(Vec<u8>),
}

impl Composer {
    pub(super) fn new<H: Host>(
        draft: Vec<MessagePart>,
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> Self {
        let (input, events) = new_input(window, cx);
        Self {
            input,
            images: Vec::new(),
            pasting: 0,
            back: if draft.is_empty() {
                Vec::new()
            } else {
                vec![draft]
            },
            to_edit: None,
            edit: None,
            escaped: None,
            files: Vec::new(),
            placeholder: SharedString::default(),
            completion: None,
            menu: None,
            recalled: None,
            _input: events,
        }
    }

    /// Its Pane is in `window` now. An input keeps to the window it was made in, and so
    /// does a subscription; what is on its way into the message goes on.
    pub(super) fn move_to<H: Host>(&mut self, window: &mut Window, cx: &mut Context<H>) {
        let before = self.input.read(cx);
        let (written, cursor) = (before.content(), before.cursor());
        (self.input, self._input) = new_input(window, cx);
        self.input.update(cx, |input, cx| {
            input.set_value(written, window, cx);
            input.set_selected_range(cursor..cursor, cx);
        });
        self.placeholder = SharedString::default();
        self.completion = None;
        self.menu = None;
    }

    /// What is written, images first, as it would be sent.
    pub(super) fn draft(&self, cx: &App) -> Vec<MessagePart> {
        let images = self
            .images
            .iter()
            .filter(|attached| !matches!(attached.state, Upload::Reading))
            .map(|attached| MessagePart::Image(attached.image.clone()));
        let written = parts(&self.input.read(cx).content());
        images
            .chain(match self.edit {
                Some(_) => written,
                None => self.after_back(written),
            })
            .collect()
    }

    /// `written` once what is to be put back is, which waits until no message is edited.
    fn after_back(&self, written: Vec<MessagePart>) -> Vec<MessagePart> {
        let back = self.back.iter().cloned();
        back.fold(written, |written, message| after(message, written))
    }

    /// A message is being written anew, or about to be.
    pub(super) fn edits(&self) -> bool {
        self.edit.is_some() || self.to_edit.is_some()
    }

    pub(super) fn is_empty(&self, cx: &App) -> bool {
        self.images.is_empty()
            && (self.edit.is_some() || self.back.is_empty())
            && self.input.read(cx).value().trim().is_empty()
    }

    fn remove_image(&mut self, id: &str) {
        let other = |attached: &Attached| attached.image.id != id;
        self.images.retain(other);
        if let Some(edit) = &mut self.edit {
            edit.aside.images.retain(other);
        }
    }

    /// Puts a message back that was not sent, or was taken back, before what is written.
    pub(super) fn give_back(&mut self, parts: Vec<MessagePart>) {
        self.back.push(parts);
    }

    /// Everything in it is on the Device.
    pub(super) fn is_ready(&self) -> bool {
        self.pasting == 0
            && self
                .images
                .iter()
                .all(|attached| matches!(attached.state, Upload::There))
    }

    /// Leaves nothing in the composer.
    pub(super) fn take<H: Host>(&mut self, window: &mut Window, cx: &mut Context<H>) -> Written {
        let written = Written {
            text: self.input.read(cx).content(),
            images: std::mem::take(&mut self.images),
        };
        self.clear(window, cx);
        written
    }

    /// Has `written` in the composer, and nothing else.
    pub(super) fn restore<H: Host>(
        &mut self,
        written: Written,
        window: &mut Window,
        cx: &mut Context<H>,
    ) {
        self.clear(window, cx);
        self.images = written.images;
        let end = written.text.text().len();
        self.input.update(cx, |input, cx| {
            input.set_value(written.text, window, cx);
            input.set_selected_range(end..end, cx);
        });
    }

    pub(super) fn clear<H: Host>(&mut self, window: &mut Window, cx: &mut Context<H>) {
        self.images.clear();
        self.completion = None;
        self.recalled = None;
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    /// Has the text begin with `@name`, in place of those of `names` it begins with.
    pub(super) fn address<H: Host>(
        &mut self,
        name: &str,
        names: &[String],
        window: &mut Window,
        cx: &mut Context<H>,
    ) {
        let token = person_token(name);
        let mut message = parts(&self.input.read(cx).content());
        let mut before = String::new();
        // What is typed and what was chosen are both text.
        while let Some(MessagePart::Text(text)) = message.first() {
            before.push_str(text);
            message.remove(0);
        }
        let rest = unaddressed(&before, names);
        let end = token.text().len();
        message.insert(0, MessagePart::Text(format!("{} {rest}", token.text())));
        let content = content(&message);
        let content = content.clone().with_token(0..end, token).unwrap_or(content);
        self.input.update(cx, |input, cx| {
            let end = content.text().len();
            input.set_value(content, window, cx);
            input.set_selected_range(end..end, cx);
        });
    }

    pub(super) fn put<H: Host>(
        &mut self,
        message: Vec<MessagePart>,
        window: &mut Window,
        cx: &mut Context<H>,
    ) {
        for part in &message {
            if let MessagePart::Image(image) = part
                && !self.images.iter().any(|here| here.image.id == image.id)
            {
                self.images.push(Attached {
                    image: image.clone(),
                    state: Upload::There,
                });
            }
        }
        self.input.update(cx, |input, cx| {
            let message = message
                .into_iter()
                .filter(|part| !matches!(part, MessagePart::Image(_)))
                .collect();
            let content = content(&after(message, parts(&input.content())));
            let end = content.text().len();
            input.set_value(content, window, cx);
            input.set_selected_range(end..end, cx);
        });
    }
}

/// `text` without the names it begins with.
fn unaddressed<'a>(text: &'a str, names: &[String]) -> &'a str {
    let mut rest = text.trim_start();
    while let Some(first) = mentions(rest, names.iter().map(String::as_str)).first()
        && first.range.start == 0
    {
        rest = rest[first.range.end..].trim_start();
    }
    rest
}

/// What is `written`, on a line of its own after `message`.
fn after(mut message: Vec<MessagePart>, written: Vec<MessagePart>) -> Vec<MessagePart> {
    if !written.is_empty() && !message.is_empty() {
        message.push(MessagePart::Text("\n".into()));
    }
    message.extend(written);
    message
}

fn new_input<H: Host>(
    window: &mut Window,
    cx: &mut Context<H>,
) -> (Entity<TextareaState>, Subscription) {
    let input = cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(MIN_LINES, MAX_LINES)
            .submit_on_enter(true)
    });
    let events = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
        match event {
            InputEvent::Change => {
                this.composer_mut().recalled = None;
                this.sync_completion(cx);
                this.draft_changed(cx);
            }
            InputEvent::PressEnter { secondary, shift } if *secondary || !shift => {
                this.submit(*secondary, window, cx);
            }
            _ => {}
        }
        cx.notify();
    });
    (input, events)
}

/// The ids of the pieces in the text: what they are, then the path.
const FILE: &str = "file:";
const FOLDER: &str = "folder:";
const PATH: &str = "path:";
/// The id of every piece that names someone: what it says is text all the same.
const PERSON: &str = "person";

/// The piece of the text that stands for a file or folder of the Workspace.
pub(super) fn reference_token(path: &str, folder: bool) -> InlineToken {
    let kind = if folder { FOLDER } else { FILE };
    InlineToken::new(format!("{kind}{path}"), format!("@{path}"))
}

/// The piece of the text that names someone of the group chat.
pub(super) fn person_token(name: &str) -> InlineToken {
    InlineToken::new(PERSON, format!("@{name}"))
}

fn path_token(path: &str) -> InlineToken {
    InlineToken::new(format!("{PATH}{path}"), path.to_owned())
        .with_label(super::entries::file_name(path).to_owned())
}

/// What is written, as the parts of a message.
fn parts(content: &InputContent) -> Vec<MessagePart> {
    let text = content.text();
    let mut parts = Vec::new();
    let mut at = 0;
    for span in content.tokens() {
        let range = span.range();
        if at < range.start {
            parts.push(MessagePart::Text(text[at..range.start].to_owned()));
        }
        at = range.end;
        let id = span.token().id();
        parts.push(if id.as_ref() == PERSON {
            MessagePart::Text(span.token().text().to_string())
        } else if let Some(path) = id.strip_prefix(PATH) {
            MessagePart::File(path.to_owned())
        } else if let Some(path) = id.strip_prefix(FOLDER) {
            MessagePart::Reference {
                path: path.into(),
                folder: true,
            }
        } else {
            MessagePart::Reference {
                path: id.strip_prefix(FILE).unwrap_or(id).into(),
                folder: false,
            }
        });
    }
    if at < text.len() {
        parts.push(MessagePart::Text(text[at..].to_owned()));
    }
    parts
}

/// The parts of a message as text with its pieces.
fn content(parts: &[MessagePart]) -> InputContent {
    let mut text = String::new();
    let mut tokens = Vec::new();
    for part in parts {
        let token = match part {
            MessagePart::Text(part) => {
                text.push_str(part);
                continue;
            }
            MessagePart::Reference { path, folder } => reference_token(path.as_str(), *folder),
            MessagePart::File(path) => path_token(path),
            MessagePart::Image(_) => continue,
        };
        let start = text.len();
        text.push_str(token.text());
        tokens.push((start..text.len(), token));
    }
    tokens
        .into_iter()
        .fold(InputContent::new(text), |content, (range, token)| {
            // A path the input takes for no piece, such as one with a line break, is text.
            content.clone().with_token(range, token).unwrap_or(content)
        })
}

/// Writing, in a Chat or a group chat.
pub(super) trait Composes: Host {
    /// Does what needs a window: puts back what came back, names dropped files and sends
    /// images that waited for the connection.
    fn settle_written(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer().edit.is_none() && !self.composer().back.is_empty() {
            for message in std::mem::take(&mut self.composer_mut().back) {
                self.composer_mut().put(message, window, cx);
            }
            self.draft_changed(cx);
        }
        let files = std::mem::take(&mut self.composer_mut().files);
        if !files.is_empty() {
            self.composer().input.update(cx, |input, cx| {
                for path in files {
                    let at = input.cursor();
                    if input
                        .replace_range_with_token(at..at, path_token(&path), window, cx)
                        .is_err()
                    {
                        input.insert(path, window, cx);
                    }
                    input.insert(" ", window, cx);
                }
            });
            self.draft_changed(cx);
        }
        let waiting: Vec<String> = self
            .composer()
            .images
            .iter()
            .filter(|attached| matches!(attached.state, Upload::Waiting(_)))
            .map(|attached| attached.image.id.clone())
            .collect();
        for id in waiting {
            self.upload(id, cx);
        }
    }

    /// What the empty composer says.
    fn show_hint(
        &mut self,
        placeholder: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composer().placeholder != placeholder {
            self.composer_mut().placeholder = placeholder.clone();
            self.composer().input.update(cx, |input, cx| {
                input.set_placeholder(placeholder, window, cx)
            });
        }
    }

    /// Has the draft kept; what is written anew in a message's place is none.
    fn draft_changed(&self, cx: &mut Context<Self>) {
        let (owner, key, pane) = (self.owner().clone(), self.key(), self.pane());
        let draft = match &self.composer().edit {
            Some(edit) => self.composer().after_back(edit.aside.parts()),
            None => self.composer().draft(cx),
        };
        // Condr may be what is updating this view.
        cx.defer(move |cx| {
            let _ = owner.update(cx, |app, cx| app.keep_chat_draft(key, pane, draft, cx));
        });
    }

    /// Takes in what is on the clipboard unless it is text the composer holds: images as
    /// content, files by their paths, a long text as a file of its own.
    fn paste(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        let mut paths = Vec::new();
        let mut images = Vec::new();
        for entry in item.entries() {
            match entry {
                ClipboardEntry::ExternalPaths(files) => paths.extend_from_slice(files.paths()),
                ClipboardEntry::Image(image) => images.push(image.bytes.clone()),
                ClipboardEntry::String(_) => {}
            }
        }
        if !paths.is_empty() {
            self.take_files(paths, cx);
            return true;
        }
        // A copied piece of a page or a sheet has a picture of itself beside its text.
        if let Some(text) = item.text().filter(|text| !text.is_empty()) {
            if text.len() <= MAX_PASTED_TEXT_BYTES {
                return false;
            }
            self.paste_as_file(text, cx);
            return true;
        }
        let pasted = !images.is_empty();
        for image in images {
            self.attach(Picture::Pasted(image), cx);
        }
        pasted
    }

    /// Files dropped, pasted or picked, which Condr sorts: it knows whether their Device has
    /// them, and hands the images back here.
    fn take_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let (owner, key, pane) = (self.owner().clone(), self.key(), self.pane());
        cx.defer(move |cx| {
            let _ = owner.update(cx, |app, cx| app.drop_files_on_pane(key, pane, paths, cx));
        });
    }

    /// Names files of the Device where the cursor is.
    fn insert_files(&mut self, paths: &[String], cx: &mut Context<Self>) {
        self.composer_mut().files.extend_from_slice(paths);
        cx.notify();
    }

    /// Puts a long pasted text into the Workspace's drops directory, on this machine too:
    /// Claude asks before it reads outside its own directory.
    fn paste_as_file(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(link) = self.image_link(cx) else {
            let _ = self.owner().update(cx, |app, cx| {
                app.report_error(t!("chat.composer.paste_not_connected"), cx)
            });
            return;
        };
        self.composer_mut().pasting += 1;
        let (workspace, root) = (self.workspace(), self.root().to_path_buf());
        cx.spawn(async move |this, cx| {
            let placed = cx
                .background_spawn(async move {
                    // Its name is the one it gets on the Device.
                    let directory =
                        std::env::temp_dir().join(format!("condr-{}", uuid::Uuid::now_v7()));
                    let file = directory.join("pasted-text.txt");
                    let placed = std::fs::create_dir(&directory)
                        .and_then(|()| std::fs::write(&file, text))
                        .map_err(|error| error.to_string())
                        .and_then(|()| {
                            condr_client::drop_file(
                                link.open()?,
                                &file,
                                workspace,
                                &condr_client::TransferCancel::default(),
                                |_, _| {},
                            )
                            .map_err(|failure| failure.detail)
                        });
                    let _ = std::fs::remove_dir_all(&directory);
                    placed
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.composer_mut().pasting -= 1;
                match placed {
                    Ok(placed) => {
                        let path = condr_core::absolute_path(&root, &placed);
                        this.insert_files(&[path.to_string_lossy().into_owned()], cx);
                    }
                    Err(error) => {
                        let _ = this.owner().update(cx, |app, cx| {
                            app.report_error(t!("chat.composer.paste_failed", reason = error), cx)
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Adds an image to the message, or says why it cannot be one.
    fn attach(&mut self, picture: Picture, cx: &mut Context<Self>) {
        let id = uuid::Uuid::now_v7().to_string();
        let name = match &picture {
            Picture::File(path) => path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned()),
            Picture::Pasted(_) => None,
        };
        self.composer_mut().images.push(Attached {
            image: ChatImage {
                id: id.clone(),
                mime: String::new(),
                name: name.clone(),
                bytes: 0,
            },
            state: Upload::Reading,
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let prepared = cx
                .background_spawn(async move {
                    let file = match picture {
                        Picture::Pasted(file) => file,
                        Picture::File(path) => {
                            let size = std::fs::metadata(&path)
                                .map_err(|_| Refused::Unreadable)?
                                .len();
                            if size > MAX_READ_BYTES {
                                return Err(Refused::TooLarge);
                            }
                            std::fs::read(&path).map_err(|_| Refused::Unreadable)?
                        }
                    };
                    prepare(file)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(attached) = this.attached(&id) else {
                    return;
                };
                match prepared {
                    Ok(prepared) => {
                        let file = Arc::new(prepared.file);
                        attached.image.mime = prepared.mime.into();
                        attached.image.bytes = file.len() as u64;
                        attached.state = Upload::Waiting(Arc::clone(&file));
                        this.images_mut().put(id.clone(), file, prepared.thumb, cx);
                        this.upload(id, cx);
                        this.draft_changed(cx);
                    }
                    Err(refused) => {
                        this.composer_mut().remove_image(&id);
                        let name = name.unwrap_or_else(|| t!("chat.image.unnamed").into_owned());
                        let error = match refused {
                            Refused::Unreadable => t!("chat.image.unreadable", name = name),
                            Refused::TooLarge => t!("chat.image.too_large", name = name),
                        };
                        let _ = this
                            .owner()
                            .update(cx, |app, cx| app.report_error(error, cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// An image of the message, or of what was put aside for one that is edited.
    fn attached(&mut self, id: &str) -> Option<&mut Attached> {
        let Composer { images, edit, .. } = self.composer_mut();
        let aside = edit.iter_mut().flat_map(|edit| &mut edit.aside.images);
        let mut all = images.iter_mut().chain(aside);
        all.find(|attached| attached.image.id == id)
    }

    /// Sends an image to the Device, which its message will name by `id`.
    fn upload(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(link) = self.image_link(cx) else {
            return;
        };
        let pane = self.pane();
        let Some(attached) = self.attached(&id) else {
            return;
        };
        let file = match &attached.state {
            Upload::Waiting(file) | Upload::Failed(file, _) => Arc::clone(file),
            _ => return,
        };
        attached.state = Upload::Going;
        cx.spawn(async move |this, cx| {
            let (going, asked) = (Arc::clone(&file), id.clone());
            let sent = cx
                .background_spawn(async move {
                    condr_client::upload_chat_image(link.open()?, pane, asked, &going)
                        .map_err(|failure| failure.detail)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(attached) = this.attached(&id) {
                    attached.state = match sent {
                        Ok(()) => Upload::There,
                        Err(error) => Upload::Failed(file, error.into()),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The images of the message, each a tile that can be opened and taken away; `refused` where
    /// the model takes none.
    fn render_attached(&mut self, refused: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.composer().images.is_empty() {
            return None;
        }
        let shown: Vec<_> = self
            .composer()
            .images
            .iter()
            .map(|attached| {
                let (status, reason) = match &attached.state {
                    Upload::Reading | Upload::Waiting(_) => (AttachmentStatus::Pending, None),
                    Upload::Going => (AttachmentStatus::Uploading, None),
                    // One of an old draft may be gone from the Device by now.
                    Upload::There if self.images().has_failed(&attached.image.id) => {
                        (AttachmentStatus::Failed, Some(t!("chat.image.gone").into()))
                    }
                    Upload::There => (AttachmentStatus::Complete, None),
                    Upload::Failed(_, reason) => (AttachmentStatus::Failed, Some(reason.clone())),
                };
                let again = matches!(attached.state, Upload::Failed(..));
                (attached.image.clone(), status, reason, again)
            })
            .collect();
        let tiles: Vec<AnyElement> = shown
            .into_iter()
            .map(|(image, status, reason, again)| {
                let picture = self.thumb(&image.id, cx);
                let name = super::images::image_name(&image);
                let id = image.id.clone();
                let alone: Rc<[ChatImage]> = [image].into();
                let (retry, remove) = (id.clone(), id.clone());
                let tile = Attachment::new()
                    .id(SharedString::from(format!("chat-attached-{id}")))
                    .small()
                    .axis(Axis::Vertical)
                    .status(status)
                    .media(match picture {
                        Some(picture) => AttachmentMedia::new().src(ImageSource::Render(picture)),
                        None => AttachmentMedia::new().child(Icon::new(Glyph::Image)),
                    })
                    .when(refused, |this| this.border_color(cx.theme().warning))
                    .tooltip(reason.unwrap_or(name))
                    // What opens it lies over the button to try again, and would take its click.
                    .when(!again, |this| {
                        this.on_click(cx.listener(move |this, _, window, cx| {
                            this.open_images(Rc::clone(&alone), 0, window, cx)
                        }))
                    })
                    .when(again, |this| {
                        this.on_retry(cx.listener(move |this, _, _, cx| {
                            this.upload(retry.clone(), cx);
                            cx.notify();
                        }))
                    })
                    .on_remove(cx.listener(move |this, _, _, cx| {
                        // Its button lies over what opens the image.
                        cx.stop_propagation();
                        this.composer_mut().remove_image(&remove);
                        this.draft_changed(cx);
                        cx.notify();
                    }));
                div()
                    .debug_selector(|| "chat-attached-image".into())
                    .flex_none()
                    .child(tile)
                    .into_any_element()
            })
            .collect();
        Some(
            v_flex()
                .debug_selector(|| "chat-attached".into())
                .px_2p5()
                .pt_2p5()
                .gap_1p5()
                .child(h_flex().flex_wrap().gap_2().children(tiles))
                .when(refused, |this| {
                    this.child(
                        div()
                            .debug_selector(|| "chat-no-images".into())
                            .text_xs()
                            .text_color(cx.theme().warning)
                            .child(t!("chat.image.model_takes_none")),
                    )
                })
                .into_any_element(),
        )
    }

    /// The frame a message is written in, its edge lit while the keyboard is there.
    fn composer_frame(&self, window: &Window, cx: &App) -> Div {
        let focused = self.composer().input.focus_handle(cx).is_focused(window);
        let theme = cx.theme();
        v_flex()
            .relative()
            .w_full()
            .min_w_0()
            .border_1()
            .border_color(if focused { theme.ring } else { theme.border })
            .rounded(FRAME_RADIUS)
            .bg(theme.background)
            // What sends is done with here; the input lets go of the key.
            .on_action(|_: &Enter, _, _| {})
    }

    /// The text, whose words begin where the icon under them does, and the key to it.
    fn render_text(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let view = cx.weak_entity();
        h_flex()
            .w_full()
            .min_w_0()
            .items_start()
            .px(px(10.))
            .pt_1()
            .child(
                div().flex_1().min_w_0().child(
                    // The least room beside the text.
                    Textarea::new(&self.composer().input)
                        .xsmall()
                        .text_sm()
                        .py_2()
                        .appearance(false)
                        .bordered(false)
                        .aria_label(t!("chat.composer.label"))
                        .on_paste(move |item, _, cx| {
                            view.update(cx, |this, cx| this.paste(item, cx))
                                .unwrap_or(false)
                        }),
                ),
            )
            .children(self.render_focus_key(window, cx))
    }

    /// The key that leads here from where the keyboard is, while nothing is written.
    fn render_focus_key(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Button> {
        let input = &self.composer().input;
        if !self.led_to()
            || input.focus_handle(cx).is_focused(window)
            || !input.read(cx).value().is_empty()
        {
            return None;
        }
        let key = key_from_here(&FocusChat, window, cx);
        // What has the keyboard may have it since this frame or be drawn first in it, and what
        // it does with the key is only known after.
        let shown = key.clone();
        cx.defer_in(window, move |_, window, cx| {
            if key_from_here(&FocusChat, window, cx) != shown {
                cx.notify();
            }
        });
        let button = key_button("chat-focus-key", key?)
            .accessibility_label(t!("keymap.action.focus_chat"))
            .on_click(cx.listener(|this, _, window, cx| {
                let input = this.composer().input.clone();
                input.update(cx, |input, cx| input.focus(window, cx));
            }));
        Some(button)
    }

    fn send_button(&self, ready: bool, cx: &mut Context<Self>) -> Button {
        Button::new("chat-send")
            .debug_selector(|| "chat-send".into())
            .primary()
            .icon(Icon::new(Glyph::ArrowUp))
            .disabled(!ready)
            .tooltip(t!("chat.composer.send"))
            .accessibility_label(t!("chat.composer.send"))
            .on_click(cx.listener(|this, _, window, cx| this.submit(false, window, cx)))
    }
}

impl<H: Host> Composes for H {}

/// A key beside the text, which does the same when it is clicked.
fn key_button(id: &'static str, key: Keystroke) -> Button {
    Button::new(id)
        .debug_selector(move || id.into())
        .ghost()
        .xsmall()
        .mt_2()
        .flex_none()
        .child(Kbd::new(key))
}

impl ChatView {
    /// Does what needs a window, and has the empty composer say what it takes.
    pub(super) fn settle_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settle_edit(window, cx);
        self.settle_written(window, cx);
        let agent = self.facts.agent.label();
        let refused = self.refused_by_text();
        let placeholder: SharedString = match refused.filter(|_| self.composer.edit.is_none()) {
            Some((_, RequestKind::PlanReview { .. })) => t!("chat.composer.plan"),
            Some(_) => t!("chat.composer.deny", agent = agent),
            None if self.model.steers() && self.facts.default_send == DefaultSend::Steer => {
                t!("chat.composer.steer")
            }
            None if self.model.state().working => t!("chat.composer.queue"),
            None if self.is_empty() && self.facts.member.is_none() => {
                t!("chat.composer.message")
            }
            None => {
                let text = plain_text(self.suggestion(cx).unwrap_or_default());
                let words: Vec<_> = text.split_whitespace().collect();
                match &self.facts.member {
                    Some(name) if words.is_empty() => t!("group.goes.to", names = name),
                    _ => words.join(" ").into(),
                }
            }
        }
        .into();
        self.show_hint(placeholder, window, cx);
    }

    /// The message the CLI expects next (ADR 0119), while nothing is written or on its way.
    fn suggestion(&self, cx: &App) -> Option<&[MessagePart]> {
        let message = &self.model.state().suggestion[..];
        let untouched = self.sending.is_empty()
            && !self.composer.edits()
            && self.composer.is_empty(cx)
            && self.composer.input.read(cx).value().is_empty();
        (untouched && !message.is_empty()).then_some(message)
    }

    /// Writes the suggestion, for the person to change or send.
    fn take_suggestion(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(message) = self.suggestion(cx).map(<[_]>::to_vec) else {
            return false;
        };
        self.composer.put(message, window, cx);
        self.draft_changed(cx);
        cx.notify();
        true
    }

    /// The model in use takes no images, and there are some.
    fn images_refused(&self) -> bool {
        !self.composer.images.is_empty() && !self.model.takes_images()
    }

    /// Whether what is written can go now.
    fn can_send(&self, cx: &App) -> bool {
        self.model.can_write()
            && self.composer.is_ready()
            && !self.images_refused()
            && !self.composer.is_empty(cx)
    }

    /// Sends what is written: as the answer to a permission request or a plan that waits,
    /// else as a message, which joins the Turn under way or queues as Settings has it, or with
    /// `other` the other way.
    pub(super) fn send_written(
        &mut self,
        other: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_send(cx) {
            return;
        }
        let parts = self.composer.draft(cx);
        let text = plain_text(&parts);
        if self.open_menu_for(text.trim(), window, cx) {
            self.composer.clear(window, cx);
            self.draft_changed(cx);
            return;
        }
        if self.composer.edit.is_some() {
            return self.send_edited(false, window, cx);
        }
        self.composer.clear(window, cx);
        self.draft_changed(cx);
        if let Some((id, _)) = self.refused_by_text() {
            let id = id.clone();
            let reason = Some(text).filter(|text| !text.trim().is_empty());
            // An image cannot be a reason, and follows the refusal into the Turn.
            let mut follows = parts;
            follows.retain(|part| matches!(part, MessagePart::Image(_)));
            self.answer(id, RequestAnswer::Deny { reason }, cx);
            if !follows.is_empty() {
                self.send(follows, self.model.steers(), cx);
            }
            return;
        }
        // The Server queues what has no Turn to join.
        let steer = (self.facts.default_send == DefaultSend::Steer) != other;
        self.send(parts, steer && !self.is_command(&text), cx);
    }

    fn interrupt(&mut self, cx: &mut Context<Self>) {
        self.ask(ChatRequest::InterruptChat(actor(self.pane)), cx);
    }

    /// `Up` in an empty composer: the last queued message comes back, else the one sent
    /// before what is here, further back each time.
    fn recall(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let first_line = self.composer.input.read(cx).cursor_position().line == 0;
        if !self.composer.is_empty(cx) && (self.composer.recalled.is_none() || !first_line) {
            return false;
        }
        let mine = |sender: Option<&Sender>| sender.is_none_or(|sender| sender.is_user_in_app());
        let queued = self
            .model
            .queue()
            .messages
            .iter()
            .rev()
            .find(|message| mine(Some(&message.sender)));
        if let (true, None, Some(queued)) = (back, self.composer.recalled, queued) {
            return self.take_back(queued.id, cx);
        }
        let at = match (self.composer.recalled, back) {
            (None, true) => 0,
            (Some(at), true) => at + 1,
            (Some(at), false) if at > 0 => at - 1,
            (Some(_), false) => {
                self.composer.clear(window, cx);
                return true;
            }
            (None, false) => return false,
        };
        let earlier = self
            .model
            .entries()
            .iter()
            .rev()
            .filter_map(|entry| match &entry.content {
                EntryContent::User(user)
                    if entry.parent.is_none() && mine(user.sender.as_ref()) =>
                {
                    // The CLI holds its images, not the Device's uploads.
                    let parts: Vec<MessagePart> = user
                        .parts
                        .iter()
                        .filter(|part| !matches!(part, MessagePart::Image(_)))
                        .cloned()
                        .collect();
                    (!plain_text(&parts).trim().is_empty()).then_some(parts)
                }
                _ => None,
            })
            .nth(at);
        let Some(earlier) = earlier else {
            return self.composer.recalled.is_some();
        };
        self.composer.clear(window, cx);
        self.composer.put(earlier, window, cx);
        self.composer.recalled = Some(at);
        self.draft_changed(cx);
        true
    }

    /// What the empty composer shows.
    #[cfg(test)]
    pub(in crate::app) fn hint(&self) -> &str {
        &self.composer.placeholder
    }

    /// The last image of the message has no picture to show.
    #[cfg(test)]
    pub(in crate::app) fn picture_failed(&self) -> bool {
        let last = self.composer.images.last();
        last.is_some_and(|attached| self.images.has_failed(&attached.image.id))
    }

    /// Why the last image of the message did not get to the Device.
    #[cfg(test)]
    pub(in crate::app) fn upload_failure(&self) -> Option<SharedString> {
        match &self.composer.images.last()?.state {
            Upload::Failed(_, reason) => Some(reason.clone()),
            _ => None,
        }
    }

    /// The frame the message is written in.
    pub(super) fn render_composer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let running = self.model.state().working;
        let ready = self.can_send(cx);
        let edit = self.render_edit(cx);
        let attached = self.render_attached(self.images_refused(), cx);
        let completion = self.render_completion(cx);
        let add = self.render_add(cx);
        let choices = self.render_choices(cx);
        let suggestion = self.suggestion(cx).is_some().then(|| {
            key_button("chat-suggestion", Keystroke::parse("tab").expect("a key"))
                .accessibility_label(t!("chat.composer.suggestion"))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.take_suggestion(window, cx);
                    let input = this.composer.input.clone();
                    input.update(cx, |input, cx| input.focus(window, cx));
                }))
        });
        let theme = cx.theme();
        // What the Agent is at goes on until the edited message is sent.
        let interrupts = running && self.composer.edit.is_none() && self.composer.is_empty(cx);
        let button = if interrupts {
            Button::new("chat-interrupt")
                .debug_selector(|| "chat-interrupt".into())
                .child(div().size(rems(0.625)).rounded(px(2.)).bg(theme.foreground))
                .tooltip(t!("chat.composer.interrupt"))
                .accessibility_label(t!("chat.composer.interrupt"))
                .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                    // The second click of a double click on Send lands here.
                    if event.click_count() == 1 {
                        this.interrupt(cx);
                    }
                }))
        } else {
            self.send_button(ready, cx)
        };
        self.composer_frame(window, cx)
            .debug_selector(|| "chat-composer".into())
            .capture_action(cx.listener(|this, _: &MoveUp, window, cx| {
                if this.move_completion(false, cx) || this.recall(true, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, window, cx| {
                if this.move_completion(true, cx) || this.recall(false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, enter: &Enter, window, cx| {
                if !enter.secondary && !enter.shift && this.take_completion(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this.take_completion(window, cx) || this.take_suggestion(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveRight, window, cx| {
                if this.take_suggestion(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                if this.composer.completion.take().is_some() {
                    cx.notify();
                } else if this.composer.input.read(cx).is_composing() {
                    return;
                } else if this.leave_edit(window, cx) || this.edit_last(cx) {
                } else if this.model.state().working {
                    this.interrupt(cx);
                } else {
                    return;
                }
                cx.stop_propagation();
            }))
            .children(edit)
            .children(attached)
            .child(self.render_text(window, cx).children(suggestion))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .px(px(6.))
                    .pb(px(6.))
                    .child(div().flex_none().child(add))
                    .child(choices)
                    .child(div().flex_none().child(button.rounded(px(999.)))),
            )
            .children(completion)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would shadow the standard one.
    use super::{content, parts, unaddressed};
    use condr_core::chat::MessagePart;

    #[test]
    fn a_message_goes_to_another_without_those_it_began_with() {
        let names = ["lead".to_owned(), "dev".to_owned()];
        assert_eq!(unaddressed("@lead @dev look", &names), "look");
        assert_eq!(unaddressed("@所有人 看一下@dev", &names), "看一下@dev");
        assert_eq!(unaddressed("ask @dev", &names), "ask @dev");
        assert_eq!(unaddressed("@dev ", &names), "");
    }

    #[test]
    fn a_draft_is_read_back_as_it_was_written() {
        let draft = vec![
            MessagePart::Text("compare ".into()),
            MessagePart::Reference {
                path: "src/app.rs".into(),
                folder: false,
            },
            MessagePart::Text(" and ".into()),
            MessagePart::Reference {
                path: "docs".into(),
                folder: true,
            },
            MessagePart::Text(" with\n".into()),
            MessagePart::File("/tmp/a b.txt".into()),
        ];
        let written = content(&draft);
        assert_eq!(
            written.text().as_ref(),
            "compare @src/app.rs and @docs with\n/tmp/a b.txt"
        );
        assert_eq!(parts(&written), draft);
    }

    #[test]
    fn an_at_sign_typed_by_hand_is_text() {
        let typed = content(&[MessagePart::Text("ask @someone".into())]);
        assert_eq!(parts(&typed), [MessagePart::Text("ask @someone".into())]);
    }

    #[test]
    fn a_path_that_cannot_be_a_piece_stays_in_the_text() {
        let odd = content(&[MessagePart::File("/tmp/a\nb".into())]);
        assert_eq!(parts(&odd), [MessagePart::Text("/tmp/a\nb".into())]);
    }
}
