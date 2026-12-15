//! The App's HTTP client (ADR 0029): GPUI gives the `HttpClient` trait and no client, so
//! this is one over the reqwest the Server already builds, through this machine's proxy
//! (ADR 0038). `cx.http_client()` hands it to whatever asks, the update check and GPUI's
//! own `img` among them.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use condr_core::ProxySetting;
use futures::TryStreamExt as _;
use futures::future::BoxFuture;
use gpui_kit::http_client::http::HeaderValue;
use gpui_kit::http_client::{AsyncBody, HttpClient, Inner, Request, Response, Url};
use gpui_kit::{App, Global};

/// The proxy the App's HTTP client goes through (ADR 0038). Only `startup::run` installs
/// a client, so tests keep GPUI's test client and never reach the network unless they set
/// this.
pub(crate) struct HttpProxy(pub(crate) ProxySetting);

impl Global for HttpProxy {}

/// Gives GPUI its HTTP client, built off the main thread: loading the platform's CA
/// certificates is not free, and nothing needs it before the first update check. At startup
/// `proxy` is `None` and `[network.proxy]` is read from the file, since this machine's
/// Server has not answered yet.
pub(crate) fn install(proxy: Option<ProxySetting>, cx: &mut App) {
    let client = cx.background_executor().spawn(async move {
        let proxy =
            proxy.unwrap_or_else(|| ProxySetting::load(condr_core::config_path().as_deref()));
        (client(&proxy), proxy)
    });
    cx.spawn(async move |cx| match client.await {
        (Ok(client), proxy) => cx.update(|cx| {
            cx.set_http_client(Arc::new(client));
            cx.set_global(HttpProxy(proxy));
        }),
        (Err(error), _) => tracing::warn!("No HTTP client, so no update check: {error}"),
    })
    .detach();
}

/// Builds the client again when this machine's proxy changed. Nothing happens before
/// startup installed one.
pub(crate) fn sync_proxy(proxy: &ProxySetting, cx: &mut App) {
    if cx
        .try_global::<HttpProxy>()
        .is_some_and(|applied| applied.0 != *proxy)
    {
        // Recorded now, so a second report while this one builds does not build again.
        cx.set_global(HttpProxy(proxy.clone()));
        install(Some(proxy.clone()), cx);
    }
}

/// GPUI's `HttpClient` over a `reqwest::Client`.
struct ReqwestClient {
    client: reqwest::Client,
    user_agent: HeaderValue,
    runtime: tokio::runtime::Handle,
}

/// reqwest needs Tokio and the GUI has none: every request runs here, on one thread.
fn runtime() -> std::io::Result<&'static tokio::runtime::Runtime> {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    if let Some(runtime) = RUNTIME.get() {
        return Ok(runtime);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()?;
    Ok(RUNTIME.get_or_init(|| runtime))
}

fn client(proxy: &ProxySetting) -> Result<ReqwestClient, String> {
    let agent = format!("Condr/{}", condr_core::build_identity());
    let builder = reqwest::Client::builder()
        .user_agent(&agent)
        .connect_timeout(Duration::from_secs(10));
    Ok(ReqwestClient {
        client: condr_server::http::client(builder, proxy).map_err(|error| error.to_string())?,
        user_agent: HeaderValue::from_str(&agent).map_err(|error| error.to_string())?,
        runtime: runtime()
            .map_err(|error| error.to_string())?
            .handle()
            .clone(),
    })
}

impl HttpClient for ReqwestClient {
    fn user_agent(&self) -> Option<&HeaderValue> {
        Some(&self.user_agent)
    }

    /// The proxy is reqwest's own business (ADR 0038); nothing asks for it here.
    fn proxy(&self) -> Option<&Url> {
        None
    }

    // shortcut: every request follows redirects, reqwest's ten, whatever its
    // `RedirectPolicy`, and a streamed request body is refused; nothing in the GUI asks
    // for either. Keep a client per policy once something does.
    fn send(
        &self,
        request: Request<AsyncBody>,
    ) -> BoxFuture<'static, gpui_kit::Result<Response<AsyncBody>>> {
        let (parts, body) = request.into_parts();
        let builder = self
            .client
            .request(parts.method, parts.uri.to_string())
            .headers(parts.headers);
        let answer = self.runtime.spawn(async move {
            let builder = match body.0 {
                Inner::Empty => builder,
                Inner::Bytes(bytes) => builder.body(bytes.into_inner()),
                Inner::AsyncReader(_) => {
                    return Err(std::io::Error::other("a streamed request body").into());
                }
            };
            let mut response = builder.send().await?;
            let (status, headers) = (response.status(), std::mem::take(response.headers_mut()));
            // The body is read on the runtime too, a chunk ahead of its reader, until it
            // ends, fails, or the reader is dropped.
            let (chunks, body) = async_channel::bounded(1);
            tokio::spawn(async move {
                while let Some(chunk) = response
                    .chunk()
                    .await
                    .map_err(std::io::Error::other)
                    .transpose()
                {
                    let failed = chunk.is_err();
                    if chunks.send(chunk).await.is_err() || failed {
                        break;
                    }
                }
            });
            let mut answer = Response::new(AsyncBody::from_reader(body.into_async_read()));
            *answer.status_mut() = status;
            *answer.headers_mut() = headers;
            Ok(answer)
        });
        Box::pin(async move { answer.await? })
    }
}

#[cfg(test)]
mod tests {
    use super::{AsyncBody, HttpClient as _, client};
    use condr_core::{ProxyMode, ProxySetting};
    use futures_lite::AsyncReadExt as _;
    use std::io::{Read as _, Write as _};

    /// The real client against a socket on this machine: the request carries Condr's user
    /// agent, and the answer's status, headers and body come back through the runtime.
    #[test]
    fn the_http_client_reads_an_answer() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/latest", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let read = stream.read(&mut request).unwrap();
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\n0.4.0",
                )
                .unwrap();
            String::from_utf8_lossy(&request[..read]).to_lowercase()
        });
        let proxy = ProxySetting {
            mode: ProxyMode::None,
            url: String::new(),
        };
        let client = client(&proxy).unwrap();
        let (status, length, body) = futures_lite::future::block_on(async {
            let mut response = client.get(&url, AsyncBody::empty(), true).await.unwrap();
            let mut body = String::new();
            response.body_mut().read_to_string(&mut body).await.unwrap();
            let length = response.headers()["content-length"].clone();
            (response.status(), length, body)
        });
        assert!(status.is_success());
        assert_eq!(length, "5");
        assert_eq!(body, "0.4.0");
        assert!(server.join().unwrap().contains("user-agent: condr/"));
    }
}
