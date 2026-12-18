use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use condr_core::protocol::{
    AdminRequest, Answer, RevokeDevice, ServerClients, ServerInvite, ServerStatus, relative_age,
    uptime_text,
};
use condr_server::ServerConfig;
use condr_server::noise::ServerIdentity;
use serde_json::json;

mod cli;
mod invite_qr;

/// The Condr Server and its command line.
///
/// `condr server` starts, stops and installs this machine's Server, which owns the
/// Workspaces, Tabs, Panes and agents. The other commands act on that Server; run
/// inside a Condr Pane they default to the Pane's own Workspace, Tab and Pane.
#[derive(Parser)]
#[command(
    name = "condr",
    bin_name = "condr",
    version = condr_core::version_text(),
    arg_required_else_help = true
)]
struct Cli {
    /// Print the bundled agent skill without connecting to a Server
    #[arg(long)]
    skill: bool,
    /// Talk to a saved remote Device (a `[[client.servers]]` name) instead of this
    /// Pane's or this machine's Server; `CONDR_DEVICE` sets the default
    #[arg(long, global = true, value_name = "NAME")]
    device: Option<String>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Manage this machine's Server
    #[command(subcommand)]
    Server(ServerCommand),
    /// Workspaces of the Server this Pane belongs to
    #[command(subcommand)]
    Workspace(cli::WorkspaceCommand),
    /// Managed Worktrees of a repository Workspace: one checkout per Agent
    #[command(subcommand)]
    Worktree(cli::WorktreeCommand),
    /// Tabs of the Server this Pane belongs to
    #[command(subcommand)]
    Tab(cli::TabCommand),
    /// Panes of the Server this Pane belongs to: split, read and type into terminals
    #[command(subcommand)]
    Pane(cli::PaneCommand),
    /// Agents detected in Panes and their prompt lifecycle
    #[command(subcommand)]
    Agent(cli::AgentCommand),
    /// Tasks of the Server this Pane belongs to: written work an Agent starts on
    #[command(subcommand)]
    Task(cli::TaskCommand),
    /// Teams of the Server this Pane belongs to: Roles a Leader Agent brings in, and the
    /// messages between them
    #[command(subcommand)]
    Team(cli::TeamCommand),
    /// Remote Devices saved in config.toml, the targets of `--device`
    #[command(subcommand)]
    Device(cli::DeviceCommand),
    /// Ports of a remote Device, forwarded to this machine (needs `--device`)
    #[command(subcommand)]
    Port(cli::PortCommand),
    /// Files of a remote Device's Workspaces, downloaded and uploaded (needs `--device`)
    #[command(subcommand)]
    File(cli::FileCommand),
    /// Installed into an agent CLI's hooks: reports one lifecycle event to the Pane's
    /// Server (ADR 0014). Inert outside a Condr Pane; always exits 0.
    #[command(hide = true)]
    AgentHook {
        #[arg(value_name = "AGENT")]
        agent: String,
        #[arg(value_name = "EVENT")]
        event: String,
    },
}

/// One Server per machine. It always answers on its private local socket; `--listen`
/// accepts Direct connections from other devices on an address too and remembers it in
/// `config.toml`.
#[derive(Subcommand)]
enum ServerCommand {
    /// Forward stdin/stdout to the running Server's private local socket (for SSH)
    Bridge {
        /// Local socket or named pipe path; defaults to the platform path
        #[arg(long, value_name = "PATH")]
        endpoint: Option<PathBuf>,
    },
    /// Start the Server detached unless it is already running
    Start {
        /// Also accept Direct connections on this address from now on (saved to config.toml)
        #[arg(long, value_name = "ADDR")]
        listen: Option<SocketAddr>,
        /// Also accept Peer-to-peer connections from now on (saved to config.toml)
        #[arg(long)]
        p2p: bool,
        /// Where the session snapshot is persisted
        #[arg(long, value_name = "PATH")]
        snapshot: Option<PathBuf>,
    },
    /// Stop the Server, wait for shutdown, then start it detached
    Restart {
        /// Also accept Direct connections on this address from now on (saved to config.toml)
        #[arg(long, value_name = "ADDR")]
        listen: Option<SocketAddr>,
        /// Also accept Peer-to-peer connections from now on (saved to config.toml)
        #[arg(long)]
        p2p: bool,
        /// Where the session snapshot is persisted
        #[arg(long, value_name = "PATH")]
        snapshot: Option<PathBuf>,
    },
    /// Report whether the Server is running, with its uptime, Session counts and recent errors
    Status {
        /// Print one JSON object instead of lines
        #[arg(long)]
        json: bool,
    },
    /// Copy this executable into the user's Condr directory and put it on PATH
    Install {
        /// Start the Server from the installed copy if none is running
        #[arg(long, conflicts_with = "restart")]
        start: bool,
        /// Stop the running Server and start it from the installed copy
        #[arg(long)]
        restart: bool,
        /// Confirm the restart without a terminal
        #[arg(long)]
        yes: bool,
        /// Print one JSON object instead of step lines
        #[arg(long)]
        json: bool,
    },
    /// Download the newest `condr` on the update channel and install it
    Upgrade {
        /// Look on this channel instead of `[client.updates] channel`
        #[arg(long, value_parser = ["stable", "nightly"])]
        channel: Option<String>,
        /// Download and install the newest build even when this one is it
        #[arg(long)]
        force: bool,
        /// Stop the running Server and start it from the new copy
        #[arg(long)]
        restart: bool,
        /// Confirm the restart without a terminal
        #[arg(long)]
        yes: bool,
    },
    /// Stop the Server, remove the installed `condr` and its PATH entry; keep your data
    Uninstall {
        /// Confirm stopping the Server without a terminal
        #[arg(long)]
        yes: bool,
        /// Print one JSON object instead of step lines
        #[arg(long)]
        json: bool,
    },
    /// Ask the Server to shut down
    Stop,
    /// Start the Server when you log in (when this machine boots on Linux), or stop
    /// doing so; without `on` or `off`, show whether it does
    Autostart {
        #[arg(value_enum)]
        state: Option<Switch>,
        /// Print one JSON object instead of a line
        #[arg(long)]
        json: bool,
    },
    /// Run the Server in the foreground
    Run {
        #[command(flatten)]
        options: RunOptions,
        /// How the previous Server crashed; its Supervisor passes this when restarting
        #[arg(long, value_name = "HOW", hide = true)]
        restarted_after: Option<String>,
    },
    /// Leave the parent session and run the Server, restarting it when it crashes
    /// (ADR 0058); `start` and every other local launch go through this
    #[command(hide = true)]
    Supervise {
        #[command(flatten)]
        options: RunOptions,
    },
    /// Print a one-time pairing code, QR code and link that pair a new device
    Invite,
    /// List the paired devices
    Clients,
    /// Revoke a paired device by its fingerprint, or a unique prefix of it, and drop its
    /// live connections
    Revoke {
        // A base64url fingerprint may start with `-`.
        #[arg(value_name = "FINGERPRINT", allow_hyphen_values = true)]
        key: String,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, clap::ValueEnum)]
enum Switch {
    On,
    Off,
}

/// What `run` takes, and `supervise` passes on to each Server it runs.
#[derive(clap::Args)]
struct RunOptions {
    /// Local socket or named pipe path; defaults to the platform path
    #[arg(long, value_name = "PATH")]
    endpoint: Option<PathBuf>,
    /// Also accept Direct connections on this address, overriding config.toml for this run
    #[arg(long, value_name = "ADDR")]
    listen: Option<SocketAddr>,
    /// Also accept Peer-to-peer connections, overriding config.toml for this run
    #[arg(long)]
    p2p: bool,
    /// Where the session snapshot is persisted
    #[arg(long, value_name = "PATH")]
    snapshot: Option<PathBuf>,
}

impl RunOptions {
    fn to_args(&self) -> Vec<std::ffi::OsString> {
        let mut args = Vec::new();
        if let Some(path) = &self.endpoint {
            args.extend(["--endpoint".into(), path.into()]);
        }
        if let Some(address) = self.listen {
            args.extend(["--listen".into(), address.to_string().into()]);
        }
        if self.p2p {
            args.push("--p2p".into());
        }
        if let Some(path) = &self.snapshot {
            args.extend(["--snapshot".into(), path.into()]);
        }
        args
    }
}

impl Cli {
    /// `try_parse_from` plus the rules clap cannot express next to a global `--device`:
    /// `--skill` stands alone, and `server` manages this machine's Server only, so a
    /// Device target (`--device` or `CONDR_DEVICE`) is refused instead of quietly
    /// stopping or reporting the wrong machine.
    fn parse_checked_from<I, T>(args: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        use clap::CommandFactory as _;
        let mut cli = Self::try_parse_from(args)?;
        if cli.skill && (cli.command.is_some() || cli.device.is_some()) {
            return Err(Self::command().error(
                clap::error::ErrorKind::ArgumentConflict,
                "the argument '--skill' cannot be used with a subcommand or '--device'",
            ));
        }
        cli.device = cli
            .device
            .or_else(|| std::env::var("CONDR_DEVICE").ok())
            .filter(|name| !name.is_empty());
        if let (Some(device), Some(Command::Server(_))) = (&cli.device, &cli.command) {
            return Err(Self::command().error(
                clap::error::ErrorKind::ArgumentConflict,
                format!(
                    "'server' manages this machine's Server and cannot target Device {device}; drop '--device' (or unset CONDR_DEVICE)"
                ),
            ));
        }
        Ok(cli)
    }
}

fn main() {
    let cli = Cli::parse_checked_from(std::env::args_os()).unwrap_or_else(|error| error.exit());
    if cli.skill {
        print!("{}", condr_core::agent_skill::SKILL);
        return;
    }
    let Some(command) = cli.command else {
        // `condr --device x` alone: the usage error clap would give for no arguments.
        use clap::CommandFactory as _;
        let _ = Cli::command().print_help();
        std::process::exit(2);
    };
    let device = cli.device.as_deref();
    std::process::exit(match command {
        Command::Server(command) => dispatch(command),
        Command::Workspace(command) => cli::run_workspace(device, command),
        Command::Worktree(command) => cli::run_worktree(device, command),
        Command::Tab(command) => cli::run_tab(device, command),
        Command::Pane(command) => cli::run_pane(device, command),
        Command::Agent(command) => cli::run_agent(device, command),
        Command::Task(command) => cli::run_task(device, command),
        Command::Team(command) => cli::run_team(device, command),
        Command::Device(command) => cli::run_device(device, command),
        Command::Port(command) => cli::run_port(device, command),
        Command::File(command) => cli::run_file(device, command),
        Command::AgentHook { agent, event } => {
            condr_core::agent_hook::run(&agent, &event);
            0
        }
    });
}

/// Every failure prints as a headline followed by indented detail lines:
///
/// ```text
/// error: failed to stop
///   nothing is listening at /run/user/1000/condr/condr.sock
/// ```
fn dispatch(command: ServerCommand) -> i32 {
    match run_server_command(command) {
        Ok(code) => code,
        Err(error) => {
            let text = error.to_string();
            let (headline, details) = text.split_once('\n').unwrap_or((&text, ""));
            report(&format!("error: {headline}"), details);
            1
        }
    }
}

/// One `label  value` line of `condr server status`, labels padded to a common width.
fn field(label: &str, value: impl std::fmt::Display) {
    println!("{label:<13} {value}");
}

/// Autostart (ADR 0057) for `condr server status` and `autostart`, `--json`.
fn autostart_json(registered: &io::Result<Option<PathBuf>>) -> serde_json::Value {
    match registered {
        Ok(path) => json!({ "enabled": path.is_some(), "path": path }),
        Err(error) => json!({ "enabled": null, "path": null, "error": error.to_string() }),
    }
}

/// Autostart (ADR 0057) as a `condr server status` line.
fn autostart_text(registered: &io::Result<Option<PathBuf>>) -> String {
    match registered {
        Ok(Some(path)) => format!("on ({})", path.display()),
        Ok(None) => "off".into(),
        Err(error) => format!("unknown ({error})"),
    }
}

/// `[network.proxy]` for `condr server status --json`.
fn proxy_json(proxy: &condr_core::ProxySetting) -> serde_json::Value {
    json!({ "mode": proxy.mode.as_str(), "url": proxy.url })
}

/// The mode, or a Manual proxy's URL without its credentials, which output pasted into
/// an issue must not carry.
fn proxy_label(proxy: &condr_core::ProxySetting) -> String {
    match proxy.manual_url() {
        Some(mut url) => {
            let _ = url.set_username("");
            let _ = url.set_password(None);
            url.to_string()
        }
        None => proxy.mode.as_str().to_owned(),
    }
}

/// Prints `headline`, then each detail line indented.
fn report(headline: &str, details: &str) {
    eprintln!("{headline}");
    for line in details.lines() {
        eprintln!("  {line}");
    }
}

/// An error whose message is a headline plus detail lines, as [`report`] prints them.
fn failure(headline: impl Into<String>, details: impl IntoIterator<Item = String>) -> io::Error {
    let mut text = headline.into();
    for detail in details {
        text.push('\n');
        text.push_str(&detail);
    }
    io::Error::other(text)
}

/// Runs one `condr server …` command; `Ok` carries the process exit code.
fn run_server_command(command: ServerCommand) -> io::Result<i32> {
    let restart = matches!(command, ServerCommand::Restart { .. });
    match command {
        ServerCommand::Bridge { endpoint } => {
            condr_server::ssh::bridge(&endpoint.unwrap_or_else(condr_host::default_socket_path))?;
            Ok(0)
        }
        ServerCommand::Start {
            listen,
            p2p,
            snapshot,
        }
        | ServerCommand::Restart {
            listen,
            p2p,
            snapshot,
        } => {
            // Shutdown terminates every Pane's process tree, including a restart CLI
            // running inside it, before that CLI could launch the replacement Server.
            if restart && std::env::var_os("CONDR_PANE_ID").is_some() {
                return Err(io::Error::other(
                    "run `condr server restart` from a terminal outside Condr; shutdown stops every Pane",
                ));
            }
            let mut config = ServerConfig::default();
            let already_running =
                !restart && condr_host::probe_server(&config.local_endpoint()).is_ok();
            if let Some(address) = listen {
                let path = config_path()?;
                condr_server::save_listen(&path, Some(address)).map_err(|error| {
                    failure(
                        format!("could not save the listen address to {}", path.display()),
                        [error.to_string()],
                    )
                })?;
                config.listen = Some(address);
            }
            if p2p {
                let path = config_path()?;
                condr_server::save_p2p(&path, true).map_err(|error| {
                    failure(
                        format!("could not save the p2p setting to {}", path.display()),
                        [error.to_string()],
                    )
                })?;
                config.p2p = true;
            }
            if let Some(path) = snapshot {
                config = config.with_snapshot_path(path);
            }
            let endpoint = if restart {
                condr_server::restart_server(config.clone())
                    .map_err(|error| failure("failed to restart the Server", [error.to_string()]))?
            } else {
                condr_host::ensure_server(&config.launch())
                    .map_err(|error| failure("failed to start the Server", [error.to_string()]))?
            };
            field(
                "Status",
                match (restart, already_running) {
                    (true, _) => "restarted",
                    (false, true) => "already running",
                    (false, false) => "started",
                },
            );
            field("Endpoint", &endpoint);
            // A setting saved just now only reaches a Server started just now; a running
            // one keeps what it was started with until `condr server restart`.
            let pending = if already_running {
                " (saved; `condr server restart` applies it)"
            } else {
                ""
            };
            match config.listen {
                Some(address) => field(
                    "Listen",
                    format_args!(
                        "tcp://{address}{}",
                        if listen.is_some() && already_running {
                            pending
                        } else if matches!(
                            condr_server::server_status(&endpoint),
                            Ok(ServerStatus {
                                running_listen: None,
                                ..
                            })
                        ) {
                            // The address was taken or not this machine's: the Server
                            // started without Direct and logged why.
                            " (not listening; see `condr server status`)"
                        } else {
                            ""
                        }
                    ),
                ),
                None => field("Listen", "off"),
            }
            field(
                "Peer-to-peer",
                format_args!(
                    "{}{}",
                    if config.p2p { "on" } else { "off" },
                    if p2p { pending } else { "" }
                ),
            );
            if (config.listen.is_some() || config.p2p) && !already_running {
                field("Next", "pair another device with `condr server invite`");
            }
            Ok(0)
        }
        ServerCommand::Status { json } => {
            let autostart = condr_host::autostart::registered();
            let endpoint = ServerConfig::default().local_endpoint();
            let status = match condr_server::server_status(&endpoint) {
                Ok(status) => status,
                Err(error) => {
                    let detail = endpoint.describe_connect_error(&error);
                    if json {
                        println!(
                            "{}",
                            json!({
                                "running": false,
                                "endpoint": endpoint.to_string(),
                                "error": detail,
                                "autostart": autostart_json(&autostart),
                            })
                        );
                    } else {
                        field("Status", "not running");
                        field("Reason", &detail);
                        field("Autostart", autostart_text(&autostart));
                    }
                    return Ok(1);
                }
            };
            let ServerStatus {
                listen,
                p2p,
                connected,
                version,
                uptime_secs,
                workspaces,
                tabs,
                panes,
                agents,
                clients,
                streams,
                recent_errors,
                running_listen,
                running_p2p,
                proxy,
                running_proxy,
            } = status;
            let identity = load_identity(&identity_directory()?)?;
            if json {
                println!(
                    "{}",
                    json!({
                        "running": true,
                        "endpoint": endpoint.to_string(),
                        "fingerprint": identity.public_key().to_string(),
                        "version": version,
                        "protocol": condr_core::protocol::PROTOCOL_VERSION,
                        "listen": listen,
                        "p2p": p2p,
                        "running_listen": running_listen,
                        "running_p2p": running_p2p,
                        "proxy": proxy_json(&proxy),
                        "running_proxy": proxy_json(&running_proxy),
                        "connected_devices": connected,
                        "uptime_secs": uptime_secs,
                        "workspaces": workspaces,
                        "tabs": tabs,
                        "panes": panes,
                        "agents": agents,
                        "clients": clients,
                        "streams": streams,
                        "recent_errors": recent_errors,
                        "autostart": autostart_json(&autostart),
                    })
                );
                return Ok(0);
            }
            field("Status", "running");
            field("Endpoint", &endpoint);
            // Same label as the GUI's Edit Server dialog, for a side-by-side check.
            field("Fingerprint", identity.public_key());
            field(
                "Version",
                format_args!(
                    "{version} (protocol {})",
                    condr_core::protocol::PROTOCOL_VERSION
                ),
            );
            field("Uptime", uptime_text(uptime_secs));
            let pending = listen != running_listen || p2p != running_p2p || proxy != running_proxy;
            match listen {
                Some(address) => field("Listen", format_args!("tcp://{address}")),
                None => field("Listen", "off"),
            }
            field("Peer-to-peer", if p2p { "on" } else { "off" });
            field("Proxy", proxy_label(&proxy));
            if pending {
                field(
                    "Pending",
                    "restart to apply the Listen, Peer-to-peer and Proxy changes",
                );
            }
            field("Autostart", autostart_text(&autostart));
            field("Workspaces", workspaces);
            field("Tabs", tabs);
            field("Panes", panes);
            field("Agents", agents);
            field("Clients", clients);
            field("Streams", format_args!("{streams} open"));
            field("Devices", format_args!("{} connected", connected.len()));
            if !recent_errors.is_empty() {
                println!();
                println!("Recent errors");
                for record in recent_errors {
                    println!(
                        "  {:<5} {:>8}  {}",
                        record.level,
                        relative_age(record.at),
                        record.message
                    );
                }
            }
            Ok(0)
        }
        ServerCommand::Install {
            start,
            restart,
            yes,
            json,
        } => condr_server::install::install(condr_server::install::InstallOptions {
            start,
            restart,
            yes,
            json,
        }),
        ServerCommand::Upgrade {
            channel,
            force,
            restart,
            yes,
        } => condr_server::upgrade::upgrade(condr_server::upgrade::UpgradeOptions {
            channel: channel
                .as_deref()
                .map(condr_core::update::UpdateChannel::parse),
            force,
            restart,
            yes,
        }),
        ServerCommand::Uninstall { yes, json } => {
            condr_server::install::uninstall(condr_server::install::UninstallOptions { yes, json })
        }
        ServerCommand::Stop => {
            let config = ServerConfig::default();
            let endpoint = config.local_endpoint();
            // Stopping is idempotent: nothing listening is the state asked for, as
            // `restart_server` already treats it.
            let status = match condr_server::stop_server(&endpoint) {
                Ok(()) => "stopped",
                Err(error) if condr_server::not_running(&error) => "not running",
                Err(error) => {
                    return Err(failure(
                        "failed to stop",
                        [endpoint.describe_connect_error(&error)],
                    ));
                }
            };
            // The Server answered "stopping"; PTYs and the final Snapshot flush follow.
            // Report only once it has released its listener, so `stopped` means stopped.
            condr_server::wait_for_shutdown(&config.socket_path)
                .map_err(|error| failure("asked the Server to stop", [error.to_string()]))?;
            field("Status", status);
            field("Endpoint", &endpoint);
            Ok(0)
        }
        ServerCommand::Autostart { state, json } => {
            match state {
                Some(Switch::On) => {
                    condr_host::autostart::enable(&condr_host::resolve_server_executable()?)
                        .map_err(|error| {
                            io::Error::other(format!("failed to turn Autostart on\n{error}"))
                        })?
                }
                Some(Switch::Off) => {
                    condr_host::autostart::disable().map_err(|error| {
                        io::Error::other(format!("failed to turn Autostart off\n{error}"))
                    })?;
                }
                None => {}
            }
            let registered = condr_host::autostart::registered();
            if json {
                println!("{}", autostart_json(&registered));
                return Ok(0);
            }
            field("Autostart", autostart_text(&registered));
            if state == Some(Switch::On) {
                println!(
                    "The Server starts {} from now on; `condr server start` starts it now.",
                    if cfg!(target_os = "linux") {
                        "when this machine boots"
                    } else {
                        "when you log in"
                    }
                );
            }
            Ok(0)
        }
        ServerCommand::Supervise { options } => {
            #[cfg(unix)]
            nix::unistd::setsid().map_err(|error| {
                io::Error::other(format!("failed to detach from the parent session: {error}"))
            })?;
            // `spawn_server` quotes the log from this line on when the Server never answers.
            eprintln!("detached process {} starting", std::process::id());
            let socket_path = options
                .endpoint
                .clone()
                .unwrap_or_else(condr_host::default_socket_path);
            condr_server::supervisor::supervise(&socket_path, &options.to_args())?;
            Ok(0)
        }
        ServerCommand::Run {
            options:
                RunOptions {
                    endpoint,
                    listen,
                    p2p,
                    snapshot,
                },
            restarted_after,
        } => {
            let mut config = match endpoint {
                Some(path) => ServerConfig::at_socket(path),
                None => ServerConfig::default(),
            };
            if let Some(address) = listen {
                config.listen = Some(address);
            }
            if p2p {
                config.p2p = true;
            }
            if let Some(path) = snapshot {
                config = config.with_snapshot_path(path);
            }
            config = config.with_cloud_url(condr_client::cloud::base_url());
            // Dropped when this arm returns, before `exit`, so the writer drains.
            let _log_guard = condr_host::logging::init(&config.log_file_stem());
            if let Some(crash) = restarted_after {
                // An error, so the crash shows among `condr server status`'s recent errors.
                tracing::error!("restarted by its Supervisor after the previous Server {crash}");
            }
            #[cfg(windows)]
            opt_out_of_power_throttling();
            // Only this machine's own Server: one a test or script/isolated starts, with
            // Condr's directories moved, leaves the person's skills folders alone, as one a
            // test starts in process does.
            if std::env::var_os("CONDR_CONFIG_DIR").is_none() {
                condr_server::refresh_skill();
            }
            condr_server::run(config)
                .map(|()| 0)
                .map_err(|error| failure("the Server stopped with an error", [error.to_string()]))
        }
        ServerCommand::Invite => {
            let config = ServerConfig::default();
            if config.listen.is_none() && !config.p2p {
                return Err(failure(
                    "neither Direct nor Peer-to-peer is enabled",
                    ["run `condr server start --listen <addr>` or `condr server start --p2p` first"
                        .to_owned()],
                ));
            }
            let Answer::CreateInvite { outcome, .. } = admin(AdminRequest::CreateInvite(()))?
            else {
                unreachable!("a Call is answered as its own method");
            };
            let ServerInvite {
                tcp,
                p2p,
                expires_in_secs,
                hosts,
                code,
                code_registered,
            } = outcome.map_err(refused)?;
            // The QR code holds the link the Companion scans: Peer-to-peer's, else the
            // Direct link at the likeliest host (ADR 0098).
            let scanned = p2p.clone().or_else(|| {
                let host = hosts.first()?;
                Some(tcp.as_deref()?.replace("<host>", host))
            });
            if let Some(lines) = scanned.as_deref().and_then(invite_qr::lines) {
                for line in lines {
                    println!("{line}");
                }
                println!();
            }
            // A code alone finds this Device through Condr Cloud; with Direct, beside an
            // address, it needs nothing else.
            match code.filter(|_| code_registered || tcp.is_some()) {
                Some(code) => field("Code", code),
                None if p2p.is_some() => field(
                    "Code",
                    "unavailable: Condr Cloud could not be reached; use the link",
                ),
                None => {}
            }
            field(
                "Expires",
                format_args!("in {} minutes", expires_in_secs / 60),
            );
            // The addresses another device enters with the code, most likely first.
            if tcp.is_some() && !hosts.is_empty() {
                field("Hosts", hosts.join(", "));
            }
            if let Some(p2p) = p2p {
                field("Peer-to-peer", p2p);
            }
            field(
                "Next",
                "scan the QR code with the Condr app, or in Condr, Connect Remote Device and enter the code",
            );
            Ok(0)
        }
        ServerCommand::Clients => {
            let Answer::ListClients { outcome, .. } = admin(AdminRequest::ListClients(()))? else {
                unreachable!("a Call is answered as its own method");
            };
            let ServerClients { clients, connected } = outcome.map_err(refused)?;
            if clients.is_empty() {
                println!("no paired devices");
                return Ok(0);
            }
            let name_width = clients
                .iter()
                .map(|client| client.name.chars().count())
                .max()
                .unwrap_or(0)
                .max("NAME".len());
            println!("{:<name_width$}  {:<14}  FINGERPRINT", "NAME", "LAST SEEN");
            for client in clients {
                let seen = if connected.contains(&client.fingerprint) {
                    "connected".to_owned()
                } else {
                    relative_age(client.last_seen)
                };
                println!(
                    "{:<name_width$}  {seen:<14}  {}",
                    client.name, client.fingerprint
                );
            }
            println!("revoke a device with `condr server revoke <fingerprint or prefix>`");
            Ok(0)
        }
        ServerCommand::Revoke { key } => {
            let no_match = || {
                failure(
                    format!("no paired device matches {key}"),
                    ["list paired devices with `condr server clients`".to_owned()],
                )
            };
            let Answer::ListClients { outcome, .. } = admin(AdminRequest::ListClients(()))? else {
                unreachable!("a Call is answered as its own method");
            };
            let ServerClients { clients, .. } = outcome.map_err(refused)?;
            // The whole fingerprint, so the Server revokes the device named here.
            let mut matches = clients.into_iter().filter(|client| {
                condr_client::PublicKey::parse(&client.fingerprint)
                    .is_ok_and(|own| own.matches_prefix(&key))
            });
            let device = matches.next().ok_or_else(no_match)?;
            if matches.next().is_some() {
                return Err(failure(
                    format!("more than one paired device matches {key}"),
                    ["use a longer fingerprint".to_owned()],
                ));
            }
            let request = AdminRequest::RevokeDevice(RevokeDevice {
                key: device.fingerprint.clone(),
            });
            let Answer::RevokeDevice { outcome, .. } = admin(request)? else {
                unreachable!("a Call is answered as its own method");
            };
            let disconnected = outcome.map_err(refused)?.disconnected;
            field(
                "Revoked",
                format_args!("{} {}", device.fingerprint, device.name),
            );
            field("Closed", format_args!("{disconnected} live connection(s)"));
            Ok(0)
        }
    }
}

/// Asks this machine's Server as Settings does: the Server alone manages the paired
/// devices and the invite (ADR 0011, ADR 0038). Its refusal is the answer's failure.
fn admin(request: AdminRequest) -> io::Result<Answer> {
    let endpoint = ServerConfig::default().local_endpoint();
    condr_server::server_admin(&endpoint, request).map_err(|error| {
        if condr_server::not_running(&error) {
            failure(
                "no Server is running on this machine",
                ["start it with `condr server start`".to_owned()],
            )
        } else {
            failure(error.to_string(), [])
        }
    })
}

/// The Server's refusal of an [`admin`] request.
fn refused(refusal: condr_core::protocol::Failure) -> io::Error {
    failure(refusal.message, [])
}

fn config_path() -> io::Result<PathBuf> {
    condr_core::config_path().ok_or_else(|| {
        failure(
            "no directory to keep config.toml in",
            ["set CONDR_CONFIG_DIR to a writable directory".to_owned()],
        )
    })
}

fn identity_directory() -> io::Result<PathBuf> {
    condr_host::identity_directory().map_err(|error| {
        failure(
            "no directory to keep this host's keys in",
            [
                error.to_string(),
                "set CONDR_DATA_DIR to a private directory".to_owned(),
            ],
        )
    })
}

fn load_identity(directory: &std::path::Path) -> io::Result<ServerIdentity> {
    ServerIdentity::load_or_create(directory).map_err(|error| {
        failure(
            format!(
                "could not load the Server identity in {}",
                directory.display()
            ),
            [error.to_string()],
        )
    })
}

/// Windows counts a process without a visible window as background work and, on a CPU
/// with efficiency cores, keeps it on those; there the Server queued behind whatever its
/// Panes ran, and every GUI waited on it. Opting out of power throttling schedules it as
/// a foreground app is. The Panes' programs do not inherit this.
#[cfg(windows)]
#[allow(unsafe_code)] // SetProcessInformation has no safe wrapper.
fn opt_out_of_power_throttling() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
        ProcessPowerThrottling, SetProcessInformation,
    };
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: the pseudo-handle is always valid, and `state` outlives the call at the size given.
    let set = unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
        )
    };
    if set == 0 {
        tracing::debug!(
            "the Server stays subject to power throttling: {}",
            io::Error::last_os_error()
        );
    }
}

/// "3 hours ago" for a Unix timestamp; coarse on purpose, a device list is not a log.
#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<ServerCommand, clap::Error> {
        Cli::try_parse_from(["condr", "server"].into_iter().chain(args.iter().copied())).map(
            |cli| match cli.command {
                Some(Command::Server(command)) => command,
                _ => panic!("expected a server command"),
            },
        )
    }

    #[test]
    fn server_commands_refuse_a_device_target() {
        let error = Cli::parse_checked_from(["condr", "--device", "lab", "server", "status"])
            .err()
            .expect("server with --device must be refused");
        assert_eq!(error.kind(), clap::error::ErrorKind::ArgumentConflict);
        let cli =
            Cli::parse_checked_from(["condr", "--device", "lab", "workspace", "list"]).unwrap();
        assert_eq!(cli.device.as_deref(), Some("lab"));
    }

    #[test]
    fn lifecycle_commands_parse_their_supported_options() {
        let ServerCommand::Start {
            listen, snapshot, ..
        } = parse(&[
            "start",
            "--listen",
            "127.0.0.1:4242",
            "--snapshot",
            "state.snapshot",
        ])
        .unwrap()
        else {
            panic!("expected start");
        };
        assert_eq!(listen, Some("127.0.0.1:4242".parse().unwrap()));
        assert_eq!(snapshot, Some("state.snapshot".into()));

        let ServerCommand::Restart {
            listen, snapshot, ..
        } = parse(&[
            "restart",
            "--listen",
            "127.0.0.1:4243",
            "--snapshot",
            "restart.snapshot",
        ])
        .unwrap()
        else {
            panic!("expected restart");
        };
        assert_eq!(listen, Some("127.0.0.1:4243".parse().unwrap()));
        assert_eq!(snapshot, Some("restart.snapshot".into()));
        assert!(matches!(
            parse(&["restart"]),
            Ok(ServerCommand::Restart {
                listen: None,
                p2p: false,
                snapshot: None
            })
        ));

        let ServerCommand::Run {
            options,
            restarted_after,
        } = parse(&[
            "run",
            "--endpoint",
            "test.sock",
            "--restarted-after",
            "panicked",
        ])
        .unwrap()
        else {
            panic!("expected run");
        };
        assert_eq!(options.endpoint, Some("test.sock".into()));
        assert_eq!(options.listen, None);
        assert_eq!(restarted_after.as_deref(), Some("panicked"));

        // The Supervisor hands each Server exactly the options it was given.
        let ServerCommand::Supervise { options } = parse(&[
            "supervise",
            "--endpoint",
            "test.sock",
            "--listen",
            "127.0.0.1:4244",
            "--p2p",
            "--snapshot",
            "state.snapshot",
        ])
        .unwrap() else {
            panic!("expected supervise");
        };
        assert_eq!(
            options.to_args(),
            [
                "--endpoint",
                "test.sock",
                "--listen",
                "127.0.0.1:4244",
                "--p2p",
                "--snapshot",
                "state.snapshot"
            ]
            .map(std::ffi::OsString::from)
        );

        assert!(matches!(
            parse(&["status"]),
            Ok(ServerCommand::Status { json: false })
        ));
        assert_eq!(uptime_text(59), "59s");
        assert_eq!(uptime_text(3_720), "1h 2m");
        assert_eq!(uptime_text(90_061), "1d 1h 1m");
        assert!(matches!(
            parse(&["install", "--restart", "--yes", "--json"]),
            Ok(ServerCommand::Install {
                start: false,
                restart: true,
                yes: true,
                json: true
            })
        ));
        assert!(matches!(
            parse(&["install", "--start"]),
            Ok(ServerCommand::Install {
                start: true,
                restart: false,
                yes: false,
                json: false
            })
        ));
        assert!(matches!(
            parse(&["upgrade"]),
            Ok(ServerCommand::Upgrade {
                channel: None,
                force: false,
                restart: false,
                yes: false
            })
        ));
        assert!(matches!(
            parse(&["upgrade", "--channel", "nightly", "--force", "--restart", "--yes"]),
            Ok(ServerCommand::Upgrade {
                channel: Some(channel),
                force: true,
                restart: true,
                yes: true
            }) if channel == "nightly"
        ));
        assert!(parse(&["upgrade", "--channel", "beta"]).is_err());
        assert!(parse(&["upgrade", "--json"]).is_err());
        assert!(matches!(
            parse(&["uninstall", "--yes", "--json"]),
            Ok(ServerCommand::Uninstall {
                yes: true,
                json: true
            })
        ));
        assert!(matches!(parse(&["stop"]), Ok(ServerCommand::Stop)));
        assert!(matches!(
            parse(&["autostart"]),
            Ok(ServerCommand::Autostart {
                state: None,
                json: false
            })
        ));
        assert!(matches!(
            parse(&["autostart", "on", "--json"]),
            Ok(ServerCommand::Autostart {
                state: Some(Switch::On),
                json: true
            })
        ));
        assert!(matches!(
            parse(&["autostart", "off"]),
            Ok(ServerCommand::Autostart {
                state: Some(Switch::Off),
                json: false
            })
        ));
        assert!(matches!(parse(&["invite"]), Ok(ServerCommand::Invite)));
        assert!(matches!(parse(&["clients"]), Ok(ServerCommand::Clients)));
        assert!(matches!(
            parse(&["revoke", "abcd"]),
            Ok(ServerCommand::Revoke { key }) if key == "abcd"
        ));
        assert!(matches!(
            parse(&["revoke", "-jAbc"]),
            Ok(ServerCommand::Revoke { key }) if key == "-jAbc"
        ));
    }

    #[test]
    fn invalid_command_option_combinations_are_rejected() {
        assert!(parse(&[]).is_err());
        assert!(parse(&["launch"]).is_err());
        // The lifecycle verbs only exist under `server`.
        assert!(Cli::try_parse_from(["condr", "start"]).is_err());
        // Only `run` takes an explicit socket path; the others use the host's Server.
        assert!(parse(&["start", "--endpoint", "test.sock"]).is_err());
        assert!(parse(&["restart", "--endpoint", "test.sock"]).is_err());
        assert!(parse(&["restart", "--detached"]).is_err());
        assert!(parse(&["run", "--detached"]).is_err());
        assert!(parse(&["supervise", "--restarted-after", "panicked"]).is_err());
        assert!(parse(&["status", "--listen", "127.0.0.1:4242"]).is_err());
        assert!(parse(&["stop", "--snapshot", "state.snapshot"]).is_err());
        assert!(parse(&["start", "--detached"]).is_err());
        assert!(parse(&["start", "--listen", "not-an-address"]).is_err());
        assert!(parse(&["revoke"]).is_err());
        assert!(parse(&["autostart", "yes"]).is_err());
        assert!(parse(&["install", "--start", "--restart"]).is_err());
        assert!(parse(&["uninstall", "--start"]).is_err());
        assert!(Cli::parse_checked_from(["condr", "--skill", "server", "stop"]).is_err());
        assert!(Cli::parse_checked_from(["condr", "server", "stop", "--skill"]).is_err());
        assert!(Cli::parse_checked_from(["condr", "--skill", "--device", "lab"]).is_err());
        assert!(Cli::parse_checked_from(["condr", "--device", "lab", "workspace", "list"]).is_ok());
        assert!(Cli::parse_checked_from(["condr", "workspace", "list", "--device", "lab"]).is_ok());
    }
}
