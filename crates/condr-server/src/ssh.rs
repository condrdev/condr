//! Client-side OpenSSH transport. The remote command only forwards the local socket.

mod config;
mod stream;

use std::fmt;
use std::io::{self, PipeReader, PipeWriter, Read, Write};
#[cfg(unix)]
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows_spawn::{Child, Command, CreationFlags, Job, SpawnOptions, Stdio};

pub use config::{ConfiguredHost, configured_hosts};
pub use stream::SshStream;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshEndpoint {
    destination: String,
    port: Option<u16>,
    binary: Option<String>,
    /// A GUI's Stream connection (ADR 0061): never on Condr's master, so it does not share
    /// the terminal connection's TCP connection. Not part of the address.
    separate: bool,
}

impl SshEndpoint {
    /// `ssh://[user@]host[:port][?bin=/absolute/path]`, including SSH config aliases
    /// and bracketed IPv6. The optional binary is a URI-encoded remote file path.
    pub fn parse(text: &str) -> io::Result<Self> {
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected ssh://[user@]host[:port][?bin=/absolute/path]",
            )
        };
        let authority = text.trim().strip_prefix("ssh://").ok_or_else(invalid)?;
        let (authority, binary) = match authority.split_once('?') {
            Some((authority, query)) => {
                let encoded = query
                    .strip_prefix("bin=")
                    .filter(|value| !value.contains(['&', '#']))
                    .ok_or_else(invalid)?;
                let path = condr_core::uri::percent_decode(encoded)
                    .filter(|path| path.starts_with('/') && !path.chars().any(char::is_control))
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidInput,
                            "bin must be an absolute remote path without control characters",
                        )
                    })?;
                (authority, Some(path))
            }
            None => (authority, None),
        };
        let (user, host_port) = authority
            .rsplit_once('@')
            .map_or((None, authority), |(user, host)| (Some(user), host));
        let valid_name = |name: &str| {
            !name.is_empty()
                && !name.starts_with('-')
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        if user.is_some_and(|user| !valid_name(user)) {
            return Err(invalid());
        }
        let (host, port) = if let Some(ipv6) = host_port.strip_prefix('[') {
            let (ip, suffix) = ipv6.split_once(']').ok_or_else(invalid)?;
            let ip = ip.parse::<std::net::Ipv6Addr>().map_err(|_| invalid())?;
            let port = if suffix.is_empty() {
                None
            } else {
                Some(suffix.strip_prefix(':').ok_or_else(invalid)?)
            };
            (format!("[{ip}]"), port)
        } else {
            let (host, port) = host_port
                .split_once(':')
                .map_or((host_port, None), |(host, port)| (host, Some(port)));
            if !valid_name(host) {
                return Err(invalid());
            }
            (host.to_owned(), port)
        };
        let port = port
            .map(|port| {
                port.parse::<u16>()
                    .ok()
                    .filter(|p| *p != 0)
                    .ok_or_else(invalid)
            })
            .transpose()?;
        Ok(Self {
            destination: user.map_or_else(|| host.clone(), |user| format!("{user}@{host}")),
            port,
            binary,
            separate: false,
        })
    }

    /// This address for a GUI's Stream connection: a second login of its own where Condr
    /// manages the ControlMaster, the person's own master where they configured one.
    pub fn separate(&self) -> Self {
        Self {
            separate: true,
            ..self.clone()
        }
    }

    pub fn destination(&self) -> &str {
        &self.destination
    }
    pub fn port(&self) -> Option<u16> {
        self.port
    }

    pub fn binary(&self) -> &str {
        self.binary.as_deref().unwrap_or("condr")
    }

    fn remote_command(&self) -> String {
        // The remote login shell parses this string. Only the executable is variable;
        // single-quote it as one POSIX shell word, including embedded quotes.
        format!(
            "exec '{}' server bridge",
            self.binary().replace('\'', "'\"'\"'")
        )
    }

    fn command(&self) -> Command {
        let mut command = Command::new("ssh");
        #[cfg(unix)]
        command.args(self.connection_sharing(&[]));
        self.configure(&mut command);
        command
    }

    /// The `ssh://` destination as OpenSSH takes it on the command line.
    fn uri(&self) -> String {
        format!(
            "ssh://{}{}",
            self.destination,
            self.port.map(|port| format!(":{port}")).unwrap_or_default()
        )
    }

    /// What `command` adds: Condr's master, or for a separate connection none at all.
    /// OpenSSH keeps the first value of an option, so these replace the options rather
    /// than follow them.
    #[cfg(unix)]
    fn connection_sharing(&self, extra: &[&str]) -> Vec<String> {
        self.sharing_for(self.multiplexing_options(extra))
    }

    /// What a separate connection makes of the options Condr would add: none when the
    /// person's own master rides, else no master at all.
    #[cfg(unix)]
    fn sharing_for(&self, options: Vec<String>) -> Vec<String> {
        if self.separate && !options.is_empty() {
            return ["-o", "ControlMaster=no", "-o", "ControlPath=none"]
                .map(str::to_owned)
                .to_vec();
        }
        options
    }

    /// Every `condr --device` call and every GUI connection is its own `ssh` process;
    /// OpenSSH connection sharing lets them ride one authenticated connection instead of
    /// paying a handshake (and possibly a second factor) each time. A user who already
    /// configured `ControlPath` for this host keeps their own master, so Condr can also
    /// reuse a session they opened interactively; otherwise Condr keeps a master of its
    /// own under the runtime directory for a minute after the last use. Windows OpenSSH
    /// has no multiplexing, so this is Unix only. `extra` lets tests point `-G` at a
    /// config file.
    #[cfg(unix)]
    fn multiplexing_options(&self, extra: &[&str]) -> Vec<String> {
        let effective = Command::new("ssh")
            .arg("-G")
            .args(extra)
            .arg(self.uri())
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let effective = match effective {
            Ok(output) if output.status.success() => output.stdout,
            // `ssh -G` failing means the connection fails too, with its own message.
            _ => return Vec::new(),
        };
        let user_has_control_path = String::from_utf8_lossy(&effective).lines().any(|line| {
            line.strip_prefix("controlpath ")
                .is_some_and(|path| path != "none")
        });
        if user_has_control_path {
            return Vec::new();
        }
        let Some(directory) = condr_core::runtime_directory() else {
            return Vec::new();
        };
        if std::fs::create_dir_all(&directory).is_err() {
            return Vec::new();
        }
        // Condr names the master itself rather than with `%C`: that token is 40 hex
        // characters, and a new master first binds `<path>.<16 random>`, which under
        // macOS's `$TMPDIR` overflows the 104-byte `sun_path`. Sixteen hex characters
        // of a hash of the effective configuration name one master per destination,
        // the same for the GUI and every CLI call.
        use sha2::Digest as _;
        let hash = sha2::Sha256::digest(&effective);
        let name: String = hash[..8].iter().map(|byte| format!("{byte:02x}")).collect();
        vec![
            "-o".into(),
            "ControlMaster=auto".into(),
            "-o".into(),
            format!(
                "ControlPath={}",
                directory.join(format!("ssh-{name}")).display()
            ),
            "-o".into(),
            "ControlPersist=60".into(),
        ]
    }

    fn configure(&self, command: &mut Command) {
        command
            .args([
                "-T",
                "-o",
                "BatchMode=yes",
                "-o",
                "RemoteCommand=none",
                "-o",
                "SessionType=default",
                "-o",
                "StdinNull=no",
                "-o",
                "ForkAfterAuthentication=no",
                "-o",
                "ClearAllForwardings=yes",
                "-o",
                "ConnectTimeout=10",
                "-o",
                "ServerAliveInterval=15",
                "-o",
                "ServerAliveCountMax=3",
            ])
            .arg(self.uri())
            .arg(self.remote_command());
    }

    pub(crate) fn connect(&self) -> io::Result<SshStream> {
        SshStream::spawn(self.command())
    }
}

impl fmt::Display for SshEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ssh://{}", self.destination)?;
        if let Some(port) = self.port {
            write!(f, ":{port}")?;
        }
        if let Some(binary) = &self.binary {
            f.write_str("?bin=")?;
            for byte in binary.bytes() {
                if byte.is_ascii_alphanumeric() || b"/._-~".contains(&byte) {
                    write!(f, "{}", char::from(byte))?;
                } else {
                    write!(f, "%{byte:02X}")?;
                }
            }
        }
        Ok(())
    }
}

/// Run only in the bridge CLI process: once either direction ends, `main` exits and
/// closes the other direction too, even if it is blocked on stdin or a local pipe.
pub fn bridge(path: &std::path::Path) -> io::Result<()> {
    // On the Server's own socket the bridge behaves like the GUI on its own machine:
    // nobody listening means start the Server, not fail. Any other path was chosen on
    // purpose and is only connected to.
    let endpoint = if path == crate::default_socket_path() {
        crate::ensure_local_server()?
    } else {
        crate::Endpoint::local(path)
    };
    let mut reader = endpoint.connect().map_err(|error| {
        io::Error::other(format!(
            "{}; start the remote Server with `condr server start`",
            endpoint.describe_connect_error(&error)
        ))
    })?;
    let mut writer = reader.try_clone()?;
    let (done, result) = mpsc::channel();
    let input_done = done.clone();
    thread::Builder::new()
        .name("condr-bridge-stdin".into())
        .spawn(move || {
            let _ = input_done.send(io::copy(&mut io::stdin().lock(), &mut writer).map(|_| ()));
        })?;
    thread::Builder::new()
        .name("condr-bridge-stdout".into())
        .spawn(move || {
            let _ = done.send((|| {
                let mut stdout = io::stdout().lock();
                let mut buffer = [0; 64 * 1024];
                loop {
                    let count = reader.read(&mut buffer)?;
                    if count == 0 {
                        return Ok(());
                    }
                    stdout.write_all(&buffer[..count])?;
                    stdout.flush()?;
                }
            })());
        })?;
    result.recv().map_err(io::Error::other)?
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn binary_is_one_literal_shell_word() {
        use std::os::unix::fs::PermissionsExt;
        let directory = std::env::temp_dir().join(format!("condr-ssh-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir(&directory).unwrap();
        let binary = directory.join("a 'quoted' \"$(echo injected)\"; binary");
        std::fs::write(&binary, "#!/bin/sh\nprintf '%s\\n' \"$0\" \"$@\"\n").unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        let endpoint = SshEndpoint::parse(&format!("ssh://host?bin={}", binary.display())).unwrap();
        let output = Command::new("sh")
            .args(["-c", &endpoint.remote_command()])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("{}\nserver\nbridge\n", binary.display())
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn multiplexing_defers_to_a_configured_control_path_and_otherwise_adds_its_own() {
        let path = std::env::temp_dir().join(format!("condr-ssh-mux-{}", uuid::Uuid::now_v7()));
        let endpoint = SshEndpoint::parse("ssh://mux-target").unwrap();

        std::fs::write(
            &path,
            "Host mux-target\n ControlMaster auto\n ControlPath ~/.ssh/cm-%C\n",
        )
        .unwrap();
        let config = path.to_str().unwrap();
        assert!(endpoint.multiplexing_options(&["-F", config]).is_empty());

        std::fs::write(&path, "Host mux-target\n User someone\n").unwrap();
        let options = endpoint.multiplexing_options(&["-F", config]);
        assert_eq!(endpoint.multiplexing_options(&["-F", config]), options);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(options.len(), 6, "{options:?}");
        assert_eq!(options[1], "ControlMaster=auto");
        let control_path = options[3].strip_prefix("ControlPath=").unwrap();
        let name = control_path.rsplit('/').next().unwrap();
        assert!(name.starts_with("ssh-") && name.len() == 20, "{options:?}");
        // OpenSSH binds `<path>.<16 random>` before renaming; it must fit macOS `sun_path`.
        assert!(control_path.len() + 17 < 104, "{options:?}");
        assert_eq!(options[5], "ControlPersist=60");
    }

    /// Without `ssh -G`: a test that forks can hold another test's socket open.
    #[cfg(unix)]
    #[test]
    fn a_separate_connection_never_rides_condrs_master_but_keeps_the_persons_own() {
        let endpoint = SshEndpoint::parse("ssh://sep-target").unwrap();
        let condrs = vec!["-o".to_owned(), "ControlMaster=auto".to_owned()];
        assert_eq!(endpoint.sharing_for(condrs.clone()), condrs);
        assert_eq!(
            endpoint.separate().sharing_for(condrs),
            ["-o", "ControlMaster=no", "-o", "ControlPath=none"]
        );
        // The person's own master: Condr adds nothing, so the separate connection rides it.
        assert!(endpoint.separate().sharing_for(Vec::new()).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn ssh_config_preserves_routes_but_cannot_replace_the_bridge_session() {
        let path = std::env::temp_dir().join(format!("condr-ssh-config-{}", uuid::Uuid::now_v7()));
        std::fs::write(&path, "Host review-target\n HostName example.invalid\n User configured-user\n Port 2222\n IdentityFile /configured/key\n ProxyJump jump-host\n StrictHostKeyChecking yes\n RemoteCommand tmux\n SessionType none\n StdinNull yes\n ForkAfterAuthentication yes\n LocalForward 8080 localhost:80\n RemoteForward 9090 localhost:90\n DynamicForward 1080\n ControlMaster auto\n ControlPersist 60\n").unwrap();
        let mut command = Command::new("ssh");
        command.arg("-G").arg("-F").arg(&path);
        SshEndpoint::parse("ssh://review-target")
            .unwrap()
            .configure(&mut command);
        let output = command
            .output()
            .expect("system OpenSSH is required for this check");
        std::fs::remove_file(path).unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let config = String::from_utf8(output.stdout).unwrap();
        for expected in [
            "hostname example.invalid",
            "user configured-user",
            "port 2222",
            "identityfile /configured/key",
            "proxyjump jump-host",
            "stricthostkeychecking true",
            "sessiontype default",
            "stdinnull no",
            "forkafterauthentication no",
            "clearallforwardings yes",
            "requesttty false",
            "controlmaster auto",
            "controlpersist 60",
        ] {
            assert!(
                config.lines().any(|line| line == expected),
                "missing {expected}: {config}"
            );
        }
        assert!(!config.lines().any(|line| line.starts_with("localforward ")
            || line.starts_with("remoteforward ")
            || line.starts_with("dynamicforward ")
            || line == "remotecommand tmux"));
    }
}
