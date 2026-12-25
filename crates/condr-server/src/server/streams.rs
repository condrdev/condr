//! The Server's end of a Stream connection (ADR 0061): after `Welcome` the connection
//! carries Streams, and each `Open` is answered here. A forward reaches this machine's own
//! loopback and nothing else.

use super::request::workspace_root;
use condr_client::{Stream, StreamConnection, isolated, splice};
use condr_core::WorkspaceId;
use condr_core::protocol::{MAX_STREAM_CHUNK, StreamError, StreamFile, StreamTarget};
use std::io::{self, Read as _};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use super::images::IMAGES;
use super::{RuntimeState, chats};
use crate::poison::OrAbort as _;
use condr_core::chat::MAX_CHAT_IMAGE_BYTES;
use condr_core::{PaneId, TerminalImageKey};
use condr_host::EndpointStream;

/// A loopback connect either answers or is refused at once; this only bounds a port
/// whose listener stopped accepting.
const LOOPBACK_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Serves one Stream connection until it ends.
pub(super) fn serve(stream: EndpointStream, client_name: &str, state: Arc<Mutex<RuntimeState>>) {
    let connection =
        match StreamConnection::serve(stream, move |stream, target| open(&state, stream, target)) {
            Ok(connection) => connection,
            Err(error) => {
                tracing::warn!(name = %client_name, "stream connection failed to start: {error}");
                return;
            }
        };
    tracing::info!(name = %client_name, "stream connection opened");
    let reason = connection.wait_closed();
    tracing::info!(name = %client_name, %reason, "stream connection closed");
}

/// Streams whose worker runs now, every Stream connection's together, for
/// `condr server status`.
static OPEN_STREAMS: AtomicU32 = AtomicU32::new(0);

pub(super) fn open_streams() -> u32 {
    OPEN_STREAMS.load(Ordering::Relaxed)
}

/// What a Stream's worker thread does with it.
type Work = dyn FnOnce(&Arc<Stream>) + Send;

fn open(state: &Arc<Mutex<RuntimeState>>, stream: Stream, target: StreamTarget) {
    let work: Box<Work> = match target {
        StreamTarget::Forward { port } => match u16::try_from(port) {
            Ok(port) if port != 0 => {
                tracing::debug!(stream = stream.id(), port, "forward opened");
                Box::new(move |stream| forward(stream, port))
            }
            _ => return stream.refuse(StreamError::InvalidPort, format!("{port} is not a port")),
        },
        StreamTarget::Download(file) => {
            tracing::debug!(stream = stream.id(), path = %file.path, "download opened");
            let state = Arc::clone(state);
            Box::new(move |stream| download(&state, stream, &file))
        }
        StreamTarget::Upload { file, replace } => {
            tracing::debug!(stream = stream.id(), path = %file.path, "upload opened");
            let state = Arc::clone(state);
            Box::new(move |stream| {
                upload(
                    &state,
                    stream,
                    file.workspace,
                    file.path.as_str(),
                    false,
                    |root| condr_core::begin_upload(root, &file.path, replace),
                );
            })
        }
        StreamTarget::Drop { workspace, name } => {
            tracing::debug!(stream = stream.id(), %name, "drop opened");
            let state = Arc::clone(state);
            Box::new(move |stream| {
                upload(&state, stream, workspace, &name, true, |root| {
                    condr_core::begin_drop(root, &name)
                });
            })
        }
        StreamTarget::Image(key) => Box::new(move |stream| image(stream, &key)),
        StreamTarget::ChatImage { pane, id } => {
            let state = Arc::clone(state);
            Box::new(move |stream| chat_image(&state, stream, pane, &id))
        }
        StreamTarget::ChatImageUpload { pane, id } => {
            let state = Arc::clone(state);
            Box::new(move |stream| chat_image_upload(&state, stream, pane, &id))
        }
        StreamTarget::Unknown => return stream.refuse(StreamError::Unsupported, ""),
    };
    // Off the reader thread, which must never block on a consumer.
    let spawned = thread::Builder::new()
        .name("condr-stream-worker".into())
        .spawn(move || {
            OPEN_STREAMS.fetch_add(1, Ordering::Relaxed);
            isolated(&Arc::new(stream), work);
            OPEN_STREAMS.fetch_sub(1, Ordering::Relaxed);
        });
    if let Err(error) = spawned {
        tracing::warn!("stream worker failed to start: {error}");
    }
}

fn download(state: &Arc<Mutex<RuntimeState>>, stream: &Arc<Stream>, file: &StreamFile) {
    let Some(root) = workspace_root(state, file.workspace).ok() else {
        return stream.refuse(StreamError::WorkspaceGone, "");
    };
    let (mut source, size) = match condr_core::open_download(&root, &file.path) {
        Ok(opened) => opened,
        Err((error, detail)) => return stream.refuse(error, detail),
    };
    stream.accept(Some(size));
    let mut buffer = vec![0; MAX_STREAM_CHUNK];
    loop {
        match source.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                if stream.write(&buffer[..read]).is_err() {
                    return;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                tracing::warn!(path = %file.path, "download failed: {error}");
                return stream.reset(StreamError::Io, error.to_string());
            }
        }
    }
    stream.finish();
    // The Client answers with its own Finish once the file is in place.
    while let Ok(Some(_)) = stream.read() {}
}

/// A terminal image's PNG (ADR 0065), encoded here on its first fetch.
fn image(stream: &Arc<Stream>, key: &TerminalImageKey) {
    let Some(png) = IMAGES.png(key) else {
        return stream.refuse(StreamError::NotFound, "");
    };
    send_whole(stream, &png);
}

fn send_whole(stream: &Arc<Stream>, image: &[u8]) {
    stream.accept(Some(image.len() as u64));
    for chunk in image.chunks(MAX_STREAM_CHUNK) {
        if stream.write(chunk).is_err() {
            return;
        }
    }
    stream.finish();
    // The Client finishes its side once it has the whole image; dropping sooner resets.
    while let Ok(Some(_)) = stream.read() {}
}

/// An image of a Chat (ADR 0115), one still kept here or from the CLI's record.
fn chat_image(state: &Mutex<RuntimeState>, stream: &Arc<Stream>, pane: PaneId, id: &str) {
    match chats::images::read(state, pane, id) {
        Ok(Some((_, image))) => send_whole(stream, &image),
        Ok(None) => stream.refuse(StreamError::NotFound, ""),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            stream.refuse(StreamError::NotFound, error.to_string());
        }
        Err(error) => stream.refuse(StreamError::Io, error.to_string()),
    }
}

/// An image added to a message of a Chat (ADR 0115), refused now when it does not open: the
/// CLI would take it and say nothing.
fn chat_image_upload(state: &Mutex<RuntimeState>, stream: &Arc<Stream>, pane: PaneId, id: &str) {
    let Some(directory) = state.lock().or_abort().chats.images_for(pane) else {
        return stream.refuse(StreamError::NotFound, "no such Chat");
    };
    stream.accept(None);
    let mut image = Vec::new();
    loop {
        match stream.read() {
            Ok(Some(data)) => image.extend_from_slice(&data),
            Ok(None) => break,
            Err(_) => return,
        }
        if image.len() > MAX_CHAT_IMAGE_BYTES {
            return stream.reset(StreamError::Other, "an image is at most 16 MiB");
        }
    }
    match chats::images::keep(&directory, pane, id, &image) {
        Ok(()) => stream.finish(),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            stream.reset(StreamError::Other, error.to_string());
        }
        Err(error) => {
            tracing::warn!("an image of a Chat was not kept: {error}");
            stream.reset(StreamError::Io, error.to_string());
        }
    }
}

/// An upload or a drop: `begin` starts it under the Workspace's root. A drop answers with
/// the path it placed the file at before finishing (ADR 0096).
fn upload(
    state: &Arc<Mutex<RuntimeState>>,
    stream: &Arc<Stream>,
    workspace: WorkspaceId,
    path: &str,
    answer_path: bool,
    begin: impl FnOnce(&std::path::Path) -> Result<condr_core::Upload, condr_core::TransferRefusal>,
) {
    let Some(root) = workspace_root(state, workspace).ok() else {
        return stream.refuse(StreamError::WorkspaceGone, "");
    };
    let mut upload = match begin(&root) {
        Ok(upload) => upload,
        Err((error, detail)) => return stream.refuse(error, detail),
    };
    // Listed while it runs, so a Server that stops meanwhile removes its temporary file.
    struct Listed<'a>(&'a Arc<Mutex<RuntimeState>>, PathBuf);
    impl Drop for Listed<'_> {
        fn drop(&mut self) {
            self.0.lock().or_abort().uploads.remove(&self.1);
        }
    }
    let temp = upload.temp_path().to_path_buf();
    state.lock().or_abort().uploads.insert(temp.clone());
    let _listed = Listed(state, temp);
    stream.accept(None);
    loop {
        match stream.read() {
            Ok(Some(data)) => {
                if let Err(error) = upload.write(&data) {
                    tracing::warn!(%path, "upload failed: {error}");
                    return stream.reset(StreamError::Io, error.to_string());
                }
            }
            Ok(None) => break,
            // Cancelled or lost: dropping the upload removes its temporary file.
            Err(_) => return,
        }
    }
    if workspace_root(state, workspace).is_err() {
        return stream.reset(StreamError::WorkspaceGone, "");
    }
    match upload.commit() {
        Ok(placed) => {
            if let Some(watcher) = &state.lock().or_abort().git_watcher {
                watcher.refresh(workspace);
            }
            if answer_path && stream.write(placed.as_str().as_bytes()).is_err() {
                return;
            }
            stream.finish();
        }
        Err((error, detail)) => {
            tracing::warn!(%path, "upload failed: {detail}");
            stream.reset(error, detail);
        }
    }
}

fn forward(stream: &Arc<Stream>, port: u16) {
    let socket = match connect_loopback(port) {
        Ok(socket) => socket,
        Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
            stream.refuse(
                StreamError::ConnectionRefused,
                format!("nothing is listening on port {port}"),
            );
            return;
        }
        Err(error) => {
            stream.refuse(StreamError::Io, error.to_string());
            return;
        }
    };
    stream.accept(None);
    splice(stream, socket);
}

/// `127.0.0.1` first, then `::1`, since many dev servers listen on IPv6 alone now that
/// Node resolves `localhost` there first.
fn connect_loopback(port: u16) -> io::Result<TcpStream> {
    let v4 = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, port));
    let socket = TcpStream::connect_timeout(&v4, LOOPBACK_CONNECT_TIMEOUT).or_else(|refused| {
        // Without IPv6 loopback the second try fails otherwise; the refusal is the answer.
        TcpStream::connect_timeout(&v6, LOOPBACK_CONNECT_TIMEOUT).map_err(|error| {
            if refused.kind() == io::ErrorKind::ConnectionRefused
                && error.kind() != io::ErrorKind::ConnectionRefused
            {
                refused
            } else {
                error
            }
        })
    })?;
    let _ = socket.set_nodelay(true);
    Ok(socket)
}
