//! `condr server upgrade` (ADR 0097): downloads this machine's headless archive from the
//! newest release on the Update Channel, checks it against that release's `SHA256SUMS`,
//! unpacks it and runs the new binary's own `condr server install` (ADR 0016), which puts
//! it in place and decides about the running Server. Only the CLI: a desktop package's
//! GUI puts its own `condr` back when it next starts.

use std::fs::File;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use condr_core::ProxySetting;
use condr_core::update::{self, Package, UpdateChannel};

const BINARY: &str = if cfg!(windows) { "condr.exe" } else { "condr" };

pub struct UpgradeOptions {
    /// `--channel`; unset, `[client.updates] channel`, else this build's.
    pub channel: Option<UpdateChannel>,
    /// Install the newest build even when this one is it.
    pub force: bool,
    /// Passed on to the new binary's `condr server install`.
    pub restart: bool,
    pub yes: bool,
}

/// One `label  value` line, in the layout of `condr server status` and `install`.
fn say(label: &str, text: impl std::fmt::Display) {
    println!("{label:<13} {text}");
}

fn failure(headline: &str, error: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("{headline}\n{error}"))
}

pub fn upgrade(options: UpgradeOptions) -> io::Result<i32> {
    let config = condr_core::config_path();
    let channel = options.channel.unwrap_or_else(|| {
        let configured = config.as_deref().and_then(|path| {
            condr_core::read_config_value(path, &["client", "updates"], "channel")
                .ok()
                .flatten()
        });
        configured
            .as_ref()
            .and_then(|value| value.as_str())
            .map_or_else(UpdateChannel::of_this_build, UpdateChannel::parse)
    });
    let proxy = ProxySetting::load(config.as_deref());
    let stage = std::env::temp_dir().join(format!("condr-upgrade-{}", uuid::Uuid::now_v7()));
    let unpacked = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(download(channel, &proxy, options.force, &stage));
    let installed = match unpacked {
        Ok(Some(condr)) => install(&condr, &options),
        Ok(None) => Ok(0),
        Err(error) => Err(error),
    };
    let _ = std::fs::remove_dir_all(&stage);
    installed
}

async fn get(client: &reqwest::Client, url: &str) -> io::Result<reqwest::Response> {
    client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| failure(&format!("failed to download {url}"), error))
}

/// Unpacks the channel's newest build into `stage` and returns its `condr`; none when this
/// build already is that build.
async fn download(
    channel: UpdateChannel,
    proxy: &ProxySetting,
    force: bool,
    stage: &Path,
) -> io::Result<Option<PathBuf>> {
    let client = condr_host::http::client(
        reqwest::Client::builder()
            .user_agent(format!("Condr/{}", condr_core::build_identity()))
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(60)),
        proxy,
    )?;
    let (url, field) = channel.latest_source();
    let answer = get(&client, url)
        .await?
        .bytes()
        .await
        .map_err(|error| failure(&format!("failed to read {url}"), error))?;
    let latest = update::read_latest(&answer, field).ok_or_else(|| {
        failure(
            "failed to find the newest build",
            format_args!("{url} named no build"),
        )
    })?;
    say("Channel", channel.as_str());
    say("This build", condr_core::build_identity());
    say("Newest", channel.build_name(&latest));
    if !force
        && !update::is_newer(
            channel,
            &latest,
            condr_core::build_identity(),
            update::this_commit(),
        )
    {
        say(
            "Up to date",
            "nothing to download; `--force` installs the newest build again",
        );
        return Ok(None);
    }

    let sums_url = channel.download_url(&latest, "SHA256SUMS");
    let sums = get(&client, &sums_url)
        .await?
        .text()
        .await
        .map_err(|error| failure(&format!("failed to read {sums_url}"), error))?;
    let (name, hash) = update::find_package(&sums, Package::Headless).ok_or_else(|| {
        failure(
            "failed to find a package",
            format_args!(
                "{} has no headless build for {}-{}",
                channel.build_name(&latest),
                std::env::consts::OS,
                std::env::consts::ARCH
            ),
        )
    })?;
    std::fs::create_dir_all(stage)?;
    let archive = stage.join(&name);
    say("Download", &name);
    let url = channel.download_url(&latest, &name);
    let mut response = get(&client, &url).await?;
    let mut file = File::create(&archive)?;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| failure(&format!("failed to download {url}"), error))?
    {
        file.write_all(&chunk)?;
    }
    file.sync_all()?;
    drop(file);
    update::verify_file(&archive, &hash)
        .map_err(|error| failure("the download is not the published package", error))?;

    // Windows' own bsdtar unpacks the ZIP too; a GNU tar earlier on PATH (Git's) cannot.
    let tar = if cfg!(windows) {
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .join("System32\\tar.exe")
    } else {
        PathBuf::from("tar")
    };
    let status = Command::new(&tar)
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(stage)
        .status()
        .map_err(|error| failure(&format!("failed to run {}", tar.display()), error))?;
    if !status.success() {
        return Err(failure(
            &format!("failed to unpack {name}"),
            format_args!("{} exited with {status}", tar.display()),
        ));
    }
    let condr = stage.join("condr-headless").join(BINARY);
    if !condr.is_file() {
        return Err(failure(
            &format!("failed to unpack {name}"),
            format_args!("it has no condr-headless/{BINARY}"),
        ));
    }
    Ok(Some(condr))
}

/// The new binary installs itself, on this terminal so it can ask about the Server.
fn install(condr: &Path, options: &UpgradeOptions) -> io::Result<i32> {
    let mut command = Command::new(condr);
    command.args(["server", "install"]);
    if options.restart {
        command.arg("--restart");
    }
    if options.yes {
        command.arg("--yes");
    }
    let status = command
        .status()
        .map_err(|error| failure("failed to run the new condr", error))?;
    Ok(status.code().unwrap_or(1))
}
