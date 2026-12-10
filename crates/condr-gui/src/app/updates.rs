//! The update check (ADR 0029) and its download (ADR 0097): whether the channel the person
//! follows has published a build newer than this one, and on macOS and Windows that
//! build's package, downloaded for the person to install when they choose.

use super::*;
use crate::app::dialogs::{DangerConfirm, confirm_danger};
use condr_core::AgentState;
use condr_core::update::{self, Package};
use futures_lite::AsyncReadExt as _;
use gpui_kit::http_client::{AsyncBody, HttpClient, Response};
use rust_i18n::t;
use std::borrow::Cow;
use std::path::Path;

pub(in crate::app) use condr_core::update::UpdateChannel;

/// The first check waits this long after start, so it never competes with startup.
pub(super) const FIRST_CHECK_DELAY: Duration = Duration::from_secs(5);
pub(super) const CHECK_INTERVAL: Duration = Duration::from_secs(5 * 60 * 60);
/// A download says how far it got at most once per this many bytes.
const PROGRESS_STEP: u64 = 1024 * 1024;
/// A connection that went quiet, as one does across sleep and a network change, fails
/// after this long instead of holding a check or a download forever.
const READ_TIMEOUT: Duration = Duration::from_secs(60);

pub(in crate::app) fn channel_label(channel: UpdateChannel) -> Cow<'static, str> {
    match channel {
        UpdateChannel::Stable => t!("updates.stable"),
        UpdateChannel::Nightly => t!("updates.nightly"),
    }
}

/// What the Updates row says. Back to `Unknown` when the channel changes or automatic
/// checks are turned off.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(in crate::app) enum UpdateState {
    #[default]
    Unknown,
    /// The last check found nothing newer, at this Unix time.
    UpToDate(u64),
    /// Why a Check failed; an automatic check's failure is only logged.
    CheckFailed(SharedString),
    Available(AvailableUpdate),
}

/// A build on the followed channel that is newer than this one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::app) struct AvailableUpdate {
    /// What the channel's source named: a version on stable, a commit on nightly.
    pub(in crate::app) latest: String,
    /// `Condr 0.2.0`, or `Nightly 1a2b3c4d5e6f`.
    pub(in crate::app) name: SharedString,
    pub(in crate::app) package: PackageState,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::app) enum PackageState {
    /// No package to download here (Linux's AppImage has no installer; a local build has
    /// no package): the page where the person picks one.
    View(SharedString),
    Downloading {
        received: u64,
        total: Option<u64>,
    },
    /// Checked against the release's `SHA256SUMS`, waiting for Install.
    Ready(PathBuf),
    Failed(SharedString),
}

/// Where packages download: only builds CI made, on macOS and Windows, whose packages open
/// an installer.
fn downloads_directory() -> Option<PathBuf> {
    if !cfg!(any(target_os = "macos", windows)) || update::this_commit().is_none() {
        return None;
    }
    condr_core::data_directory().map(|directory| directory.join("updates"))
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// The proxy the App's HTTP client goes through (ADR 0038). Only `startup::run` installs
/// a client, so tests keep GPUI's test client and never reach GitHub unless they set this.
pub(super) struct HttpProxy(pub(super) ProxySetting);

impl Global for HttpProxy {}

/// Gives GPUI its HTTP client, built off the main thread: loading the platform's CA
/// certificates is not free, and nothing needs it before the first check. At startup
/// `proxy` is `None` and `[network.proxy]` is read from the file, since this machine's
/// Server has not answered yet.
pub(super) fn install_http_client(proxy: Option<ProxySetting>, cx: &mut App) {
    let client = cx.background_executor().spawn(async move {
        let proxy =
            proxy.unwrap_or_else(|| ProxySetting::load(condr_core::config_path().as_deref()));
        (http_client(&proxy), proxy)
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
pub(super) fn sync_http_proxy(proxy: &ProxySetting, cx: &mut App) {
    if cx
        .try_global::<HttpProxy>()
        .is_some_and(|applied| applied.0 != *proxy)
    {
        // Recorded now, so a second report while this one builds does not build again.
        cx.set_global(HttpProxy(proxy.clone()));
        install_http_client(Some(proxy.clone()), cx);
    }
}

/// Not `ReqwestClient::proxy_and_user_agent`: it cannot turn system proxy detection off.
fn http_client(proxy: &ProxySetting) -> Result<reqwest_client::ReqwestClient, String> {
    // The preconfigured TLS installs a crypto provider: with both ring (iroh) and
    // aws-lc-rs in the build, rustls cannot pick one on its own.
    let builder = gpui_pre_reqwest::Client::builder()
        .use_preconfigured_tls(http_client_tls::tls_config())
        .user_agent(format!("Condr/{}", condr_core::build_identity()))
        .connect_timeout(Duration::from_secs(10));
    let builder = match (proxy.mode, proxy.manual_url()) {
        (ProxyMode::System, _) => builder,
        (ProxyMode::Manual, Some(url)) => builder
            .proxy(gpui_pre_reqwest::Proxy::all(url.as_str()).map_err(|error| error.to_string())?),
        (ProxyMode::None | ProxyMode::Manual, _) => builder.no_proxy(),
    };
    builder
        .build()
        .map(Into::into)
        .map_err(|error| error.to_string())
}

impl Condr {
    /// This machine's proxy reaches the GUI's own HTTP client; a remote Device's does not.
    pub(super) fn sync_local_settings(&self, key: ConnectionKey, cx: &mut App) {
        if let Some(connection) = self
            .connections
            .iter()
            .find(|c| c.key == key && matches!(c.endpoint, Endpoint::Local(_)))
        {
            sync_http_proxy(&connection.model.settings.proxy, cx);
        }
    }
}

/// The answer at `url`, once it said 200.
async fn fetch(client: &Arc<dyn HttpClient>, url: &str) -> Result<Response<AsyncBody>, String> {
    let response = client
        .get(url, AsyncBody::empty(), true)
        .await
        .map_err(|error| error.to_string())?;
    if !response.status().is_success() {
        return Err(t!("updates.answered", url = url, status = response.status()).into_owned());
    }
    Ok(response)
}

/// One read of `body`, failing after `READ_TIMEOUT` without a byte. Not reqwest's own
/// read timeout: that needs a Tokio runtime, and Kit's client reads bodies outside it.
async fn read_some(
    executor: &BackgroundExecutor,
    body: &mut AsyncBody,
    buffer: &mut [u8],
) -> Result<usize, String> {
    let read = async { body.read(buffer).await.map_err(|error| error.to_string()) };
    let timeout = async {
        executor.timer(READ_TIMEOUT).await;
        Err(std::io::Error::from(std::io::ErrorKind::TimedOut).to_string())
    };
    futures_lite::future::or(read, timeout).await
}

async fn fetch_all(
    executor: &BackgroundExecutor,
    client: &Arc<dyn HttpClient>,
    url: &str,
) -> Result<Vec<u8>, String> {
    let mut body = fetch(client, url).await?.into_body();
    let (mut all, mut buffer) = (Vec::new(), vec![0; 64 * 1024]);
    loop {
        match read_some(executor, &mut body, &mut buffer).await? {
            0 => return Ok(all),
            read => all.extend_from_slice(&buffer[..read]),
        }
    }
}

/// The channel's newest build: `field` of the JSON at `url`, or without a field the
/// version `url` answers as plain text.
async fn fetch_latest(
    executor: BackgroundExecutor,
    client: Arc<dyn HttpClient>,
    url: &str,
    field: Option<&str>,
) -> Result<String, String> {
    let body = fetch_all(&executor, &client, url).await?;
    update::read_latest(&body, field).ok_or_else(|| match field {
        None => t!("updates.no_version", url = url).into_owned(),
        Some(field) => t!("updates.no_field", field = field, url = url).into_owned(),
    })
}

/// Downloads this machine's package of `latest` into `directory`, as `<name>.part` until
/// it matches the release's `SHA256SUMS`, and leaves no other file there. A package
/// already there was checked before it got its name.
async fn download_package(
    executor: BackgroundExecutor,
    client: Arc<dyn HttpClient>,
    channel: UpdateChannel,
    latest: String,
    directory: PathBuf,
    progress: async_channel::Sender<(u64, Option<u64>)>,
) -> Result<PathBuf, String> {
    let sums_url = channel.download_url(&latest, "SHA256SUMS");
    let sums = fetch_all(&executor, &client, &sums_url).await?;
    let (name, hash) = update::find_package(&String::from_utf8_lossy(&sums), Package::Desktop)
        .ok_or_else(|| t!("updates.no_package", url = sums_url).into_owned())?;
    let path = directory.join(&name);
    if !path.is_file() {
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let response = fetch(&client, &channel.download_url(&latest, &name)).await?;
        let total = response
            .headers()
            .get("content-length")
            .and_then(|length| length.to_str().ok()?.parse().ok());
        let mut body = response.into_body();
        let partial = directory.join(format!("{name}.part"));
        let mut file = std::fs::File::create(&partial).map_err(|error| error.to_string())?;
        let mut buffer = vec![0; 64 * 1024];
        let (mut received, mut reported) = (0, 0);
        loop {
            let read = read_some(&executor, &mut body, &mut buffer).await?;
            if read == 0 {
                break;
            }
            std::io::Write::write_all(&mut file, &buffer[..read])
                .map_err(|error| error.to_string())?;
            received += read as u64;
            if received >= reported + PROGRESS_STEP {
                reported = received;
                // A full channel means the last report is not shown yet; this one can go.
                let _ = progress.try_send((received, total));
            }
        }
        file.sync_all().map_err(|error| error.to_string())?;
        drop(file);
        update::verify_file(&partial, &hash).map_err(|error| {
            if error.kind() == std::io::ErrorKind::InvalidData {
                t!("updates.mismatch", file = name).into_owned()
            } else {
                error.to_string()
            }
        })?;
        std::fs::rename(&partial, &path).map_err(|error| error.to_string())?;
    }
    remove_downloads(&directory, Some(&path));
    Ok(path)
}

/// Deletes what `directory` holds but `keep`, best effort: a package an installer still
/// runs from goes on the next try.
fn remove_downloads(directory: &Path, keep: Option<&Path>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if Some(path.as_path()) != keep {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Opens the package as the person would have: the disk image, marked downloaded as a
/// browser marks it, so Gatekeeper checks the app dragged out of it when it first opens,
/// or the installer with its wizard.
fn open_installer(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let run = |command: &mut std::process::Command| match command.status() {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(status.to_string()),
            Err(error) => Err(error.to_string()),
        };
        run(std::process::Command::new("xattr")
            .args(["-w", "com.apple.quarantine"])
            .arg(format!("0081;{:x};Condr;", now()))
            .arg(path))?;
        run(std::process::Command::new("open").arg("--").arg(path))
    }
    #[cfg(windows)]
    {
        std::process::Command::new(path)
            .spawn()
            .map(drop)
            .map_err(|error| error.to_string())
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        // Nothing downloads here (`downloads_directory`).
        Err(path.display().to_string())
    }
}

/// Owns the update preferences, result, acknowledgement, download and repeating check
/// task. The root keeps this value; Settings only reads it or invokes its commands.
pub(super) struct UpdateCheck {
    automatic: bool,
    channel: UpdateChannel,
    state: UpdateState,
    /// Opening Settings clears the dot until a check finds a newer build again.
    seen: bool,
    /// Only a manual check makes the Check button spin.
    checking: bool,
    /// Where packages download; none where Condr only names the update ([`PackageState::View`]).
    pub(super) downloads: Option<PathBuf>,
    _automatic_task: Task<()>,
    _download_task: Task<()>,
}

impl UpdateCheck {
    pub(super) fn new(automatic: bool, channel: UpdateChannel) -> Self {
        Self {
            automatic,
            channel,
            state: UpdateState::Unknown,
            seen: false,
            checking: false,
            downloads: downloads_directory(),
            _automatic_task: Task::ready(()),
            _download_task: Task::ready(()),
        }
    }

    pub(super) fn automatic(&self) -> bool {
        self.automatic
    }

    pub(super) fn channel(&self) -> UpdateChannel {
        self.channel
    }

    pub(super) fn state(&self) -> &UpdateState {
        &self.state
    }

    pub(super) fn checking(&self) -> bool {
        self.checking
    }

    /// Whether a newer build downloads here, rather than only being named.
    pub(super) fn downloads(&self) -> bool {
        self.downloads.is_some()
    }

    /// A newer build is ready to install, or to pick by hand, and Settings has not been
    /// opened since: the sidebar's Settings button carries a dot and Settings opens on it.
    pub(super) fn pending(&self) -> bool {
        matches!(
            &self.state,
            UpdateState::Available(update)
                if matches!(update.package, PackageState::View(_) | PackageState::Ready(_))
        ) && !self.seen
    }

    pub(super) fn mark_seen(&mut self) {
        self.seen = true;
    }

    /// Forgets what the checks found, and stops a download.
    fn forget(&mut self) {
        self.state = UpdateState::Unknown;
        self._download_task = Task::ready(());
    }

    fn set_automatic(&mut self, enabled: bool, cx: &mut Context<Condr>) -> bool {
        if self.automatic == enabled {
            return false;
        }
        self.automatic = enabled;
        if enabled {
            self.start_automatic(Duration::ZERO, cx);
        } else {
            self._automatic_task = Task::ready(());
            self.forget();
        }
        true
    }

    /// A channel change forgets the old result and checks immediately, outside the
    /// five-hour schedule, when automatic checks are enabled.
    fn set_channel(&mut self, channel: UpdateChannel, cx: &mut Context<Condr>) -> bool {
        if self.channel == channel {
            return false;
        }
        self.channel = channel;
        self.forget();
        if self.automatic {
            self.check(false, cx).detach();
        }
        true
    }

    /// The first automatic check after `delay`, then one every five hours; replacing the
    /// task stops them. Each checks the channel current when it runs.
    pub(super) fn start_automatic(&mut self, delay: Duration, cx: &mut Context<Condr>) {
        if !self.automatic {
            return;
        }
        self._automatic_task = cx.spawn(async move |this, cx| {
            let mut delay = delay;
            loop {
                cx.background_executor().timer(delay).await;
                delay = CHECK_INTERVAL;
                let Ok(check) = this.update(cx, |this, cx| this.updates.check(false, cx)) else {
                    break;
                };
                check.await;
            }
        });
    }

    /// One check of the current channel. `manual` is the Check button: its spinner turns
    /// while the request runs and its failure shows in the row. An automatic check only
    /// logs its failure, and the next one retries.
    fn check(&mut self, manual: bool, cx: &mut Context<Condr>) -> Task<()> {
        let channel = self.channel;
        let (url, field) = channel.latest_source();
        if manual {
            self.checking = true;
        }
        cx.spawn(async move |this, cx| {
            let client = cx.update(|cx| cx.http_client());
            let executor = cx.background_executor().clone();
            let latest = executor
                .spawn(fetch_latest(executor.clone(), client, url, field))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.updates.finish(channel, latest, manual, cx);
                cx.notify();
            });
        })
    }

    fn finish(
        &mut self,
        channel: UpdateChannel,
        latest: Result<String, String>,
        manual: bool,
        cx: &mut Context<Condr>,
    ) {
        if manual {
            self.checking = false;
        }
        // The channel changed while the request ran: its answer is about the old one.
        if channel != self.channel {
            return;
        }
        let latest = match latest {
            Ok(latest) => latest,
            Err(error) if manual => {
                self.state = UpdateState::CheckFailed(error.into());
                return;
            }
            Err(error) => {
                tracing::warn!(
                    "Update check on the {} channel failed: {error}",
                    channel.as_str()
                );
                return;
            }
        };
        if !update::is_newer(
            channel,
            &latest,
            condr_core::build_identity(),
            update::this_commit(),
        ) {
            self.forget();
            self.state = UpdateState::UpToDate(now());
            // What was downloaded is installed now, or was never newer.
            if let Some(directory) = self.downloads.clone() {
                cx.background_executor()
                    .spawn(async move { remove_downloads(&directory, None) })
                    .detach();
            }
            return;
        }
        if let UpdateState::Available(found) = &self.state
            && found.latest == latest
        {
            match &found.package {
                // The same build keeps its download, finished or running.
                PackageState::Downloading { .. } => return,
                // Unless its package was deleted since.
                PackageState::Ready(path) if !path.is_file() => {}
                PackageState::View(_) | PackageState::Ready(_) => {
                    self.seen = false;
                    return;
                }
                PackageState::Failed(_) => {}
            }
        }
        let name = channel.build_name(&latest).into();
        let package = if self.downloads.is_some() {
            PackageState::Downloading {
                received: 0,
                total: None,
            }
        } else {
            self.seen = false;
            PackageState::View(channel.release_page().into())
        };
        self.state = UpdateState::Available(AvailableUpdate {
            latest,
            name,
            package,
        });
        self.download(cx);
    }

    /// Downloads the package of the build the state names, when it is waiting for one.
    fn download(&mut self, cx: &mut Context<Condr>) {
        let (UpdateState::Available(found), Some(directory)) = (&self.state, &self.downloads)
        else {
            return;
        };
        if !matches!(found.package, PackageState::Downloading { .. }) {
            return;
        }
        let (channel, latest, directory) = (self.channel, found.latest.clone(), directory.clone());
        self._download_task = cx.spawn(async move |this, cx| {
            let client = cx.update(|cx| cx.http_client());
            let (progress, reports) = async_channel::bounded(1);
            let executor = cx.background_executor().clone();
            let download = executor.spawn(download_package(
                executor.clone(),
                client,
                channel,
                latest,
                directory,
                progress,
            ));
            // Until the download drops its sender.
            while let Ok((received, total)) = reports.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.updates
                        .set_package(PackageState::Downloading { received, total });
                    cx.notify();
                });
            }
            let package = match download.await {
                Ok(path) => PackageState::Ready(path),
                Err(error) => {
                    tracing::warn!("Update download failed: {error}");
                    PackageState::Failed(error.into())
                }
            };
            let _ = this.update(cx, |this, cx| {
                if matches!(package, PackageState::Ready(_)) {
                    this.updates.seen = false;
                }
                this.updates.set_package(package);
                cx.notify();
            });
        });
    }

    /// What the download of the available build reached. Dropping the task stops a
    /// download, so whatever reports is about the build the state names.
    fn set_package(&mut self, package: PackageState) {
        if let UpdateState::Available(found) = &mut self.state {
            found.package = package;
        }
    }

    /// What the screenshots show, without a check or a download behind it.
    #[cfg(all(feature = "test-support", target_os = "macos"))]
    pub(super) fn show(&mut self, state: UpdateState) {
        self.downloads.get_or_insert_default();
        self.state = state;
    }

    fn ready_package(&self) -> Option<PathBuf> {
        match &self.state {
            UpdateState::Available(AvailableUpdate {
                package: PackageState::Ready(path),
                ..
            }) => Some(path.clone()),
            _ => None,
        }
    }
}

impl Condr {
    pub(in crate::app) fn set_auto_check_updates(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.updates.set_automatic(enabled, cx) {
            self.save_auto_check_updates(cx);
            cx.notify();
        }
    }

    pub(in crate::app) fn set_update_channel(
        &mut self,
        channel: UpdateChannel,
        cx: &mut Context<Self>,
    ) {
        if self.updates.set_channel(channel, cx) {
            self.save_update_channel(cx);
            cx.notify();
        }
    }

    /// The Check button works with automatic checks off, and leaves their schedule alone.
    pub(in crate::app) fn check_for_updates_now(&mut self, cx: &mut Context<Self>) {
        self.updates.check(true, cx).detach();
        cx.notify();
    }

    /// Retry after a failed download.
    pub(in crate::app) fn download_update_again(&mut self, cx: &mut Context<Self>) {
        self.updates.set_package(PackageState::Downloading {
            received: 0,
            total: None,
        });
        self.updates.download(cx);
        cx.notify();
    }

    /// Quits into the downloaded package's installer. On Windows the installer stops this
    /// machine's Server before it replaces it (`packaging/condr.iss`), so Agents at work
    /// are named first.
    pub(in crate::app) fn install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.updates.ready_package() else {
            return;
        };
        let busy = self
            .connections
            .iter()
            .filter(|c| matches!(c.endpoint, Endpoint::Local(_)))
            .flat_map(|c| c.model.agents.values())
            .any(|agent| matches!(agent.state, AgentState::Working | AgentState::Blocked));
        if !(cfg!(windows) && busy) {
            return self.quit_into_installer(path, window, cx);
        }
        let confirm = DangerConfirm {
            title: t!("updates.install.title").into_owned(),
            description: t!("updates.install.description").into_owned(),
            ok: t!("updates.install.ok").into(),
            cancel: t!("updates.install.cancel").into(),
        };
        confirm_danger(
            cx.weak_entity(),
            confirm,
            move |this, window, cx| this.quit_into_installer(path.clone(), window, cx),
            window,
            cx,
        );
    }

    /// Quitting asks about unsaved files and running transfers first; the installer opens
    /// only once nothing holds the GUI back.
    fn quit_into_installer(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_quit(
            Box::new(move |_, _, cx| {
                let open = cx
                    .background_executor()
                    .spawn(async move { open_installer(&path) });
                cx.spawn(async move |this, cx| match open.await {
                    Ok(()) => cx.update(|cx| cx.quit()),
                    Err(error) => {
                        let _ = this.update(cx, |this, cx| {
                            this.report_error(
                                t!("updates.open_failed", error = error).into_owned(),
                                cx,
                            );
                        });
                    }
                })
                .detach();
            }),
            window,
            cx,
        );
    }
}
