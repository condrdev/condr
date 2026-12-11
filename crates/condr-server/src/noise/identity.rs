//! Host identity, authorized devices and one-time invitation storage.

use super::*;

/// How long an invite stays redeemable.
pub const INVITE_TTL: Duration = Duration::from_secs(10 * 60);

/// Wrong tries that retire an Invite's pairing code; its link keeps working (ADR 0098).
pub const CODE_TRIES: u8 = 5;

const DEVICE_KEY_FILE: &str = "device-key";

const AUTHORIZED_FILE: &str = "authorized-clients.json";

/// compat(0.1.13): the line file `authorized-clients.json` replaced, which ADR 0033's move
/// out of the configuration directory still moves by this name. Goes with
/// `convert_legacy_list` (ADR 0047).
const LEGACY_AUTHORIZED_FILE: &str = "authorized-clients";

const LOCK_FILE: &str = "identity.lock";

/// The Server host's Device key plus the devices it accepts.
///
/// With a store directory the authorized list lives in a file only the running Server
/// edits, for Settings and the CLI alike, and the pending invite only in its memory, so a
/// restart drops it (ADR 0011); without one only `always_authorized` peers can connect.
pub struct ServerIdentity {
    pub(super) key: DeviceKey,
    store: Option<PathBuf>,
    always_authorized: Vec<PublicKey>,
    invite: Mutex<Option<Invite>>,
    /// Told when a pairing code is spent or retired, so Condr Cloud forgets its slot.
    code_released: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

/// One entry of `authorized-clients.json`.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AuthorizedClient {
    #[serde(with = "device_id")]
    pub key: PublicKey,
    pub name: String,
    pub paired_at: u64,
    /// When the device last completed a handshake, as Unix seconds.
    pub last_seen: u64,
    /// Whether the device last said `push` in `Hello`; a missing field reads as false
    /// (ADR 0047).
    #[serde(default)]
    pub push: bool,
}

/// `AuthorizedClient::key` in JSON: the Device id, the fingerprint people see.
mod device_id {
    use super::PublicKey;

    pub fn serialize<S: serde::Serializer>(
        key: &PublicKey,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_str(key)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<PublicKey, D::Error> {
        let text = <String as serde::Deserialize>::deserialize(deserializer)?;
        PublicKey::parse(&text).map_err(serde::de::Error::custom)
    }
}

/// The one redeemable invite of a Server; a new invite replaces it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Invite {
    pub secret: Secret,
    pub expires_at: u64,
    /// Its pairing code (ADR 0098), until [`CODE_TRIES`] wrong tries retire it.
    pub code: Option<PairingCode>,
    failures: u8,
}

/// Where the pending Invite's pairing code stands, for an exchange about to start.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CodeStatus {
    Open(PairingCode),
    /// Wrong too many times; the Invite's link still pairs.
    Retired,
    /// No Invite is pending: none was made, it expired or it was used.
    Gone,
}

/// What one confirmed or failed exchange did to the pending Invite's code.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CodeTry {
    /// The code is right: the Invite it stands for.
    Redeemed(Secret),
    Wrong,
    /// Wrong too many times, this try included.
    Retired,
    /// The Invite expired, was used or was replaced while the exchange ran.
    Gone,
}

impl Invite {
    /// Seconds until it expires, none once it has.
    pub fn expires_in(&self) -> u64 {
        self.expires_at.saturating_sub(now())
    }
}

impl ServerIdentity {
    /// The identity stored in `directory`: `device-key`, the one key this machine also
    /// connects out with, plus the paired devices kept beside it.
    /// Processes on the host itself use the local socket, so no device is authorized by
    /// default. A machine whose key is created now has no paired devices either: an
    /// `authorized-clients.json` left from before the key existed can never match, so it goes.
    pub fn load_or_create(directory: &Path) -> io::Result<Self> {
        let key = with_store_lock(directory, || {
            let path = directory.join(DEVICE_KEY_FILE);
            if !path.exists() {
                match fs::remove_file(directory.join(AUTHORIZED_FILE)) {
                    Ok(()) => {
                        tracing::warn!(
                            "device-key created; discarded the old authorized-clients.json"
                        )
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
            load_or_create_key(&path)
        })?;
        Ok(Self {
            key,
            store: Some(directory.to_path_buf()),
            always_authorized: Vec::new(),
            invite: Mutex::new(None),
            code_released: Mutex::new(None),
        })
    }

    /// A fresh key with no store, for tests and short-lived Servers.
    pub fn ephemeral() -> io::Result<Self> {
        Ok(Self {
            key: DeviceKey::generate()?,
            store: None,
            always_authorized: Vec::new(),
            invite: Mutex::new(None),
            code_released: Mutex::new(None),
        })
    }

    pub fn with_authorized(mut self, peer: PublicKey) -> Self {
        self.always_authorized.push(peer);
        self
    }

    pub fn public_key(&self) -> PublicKey {
        self.key.public()
    }

    /// The directory holding its paired devices, or why it has none.
    fn store(&self) -> io::Result<&Path> {
        self.store.as_deref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "this Server cannot pair devices",
            )
        })
    }

    /// The devices paired with it.
    pub fn paired(&self) -> io::Result<Vec<AuthorizedClient>> {
        read_authorized(self.store()?)
    }

    /// Unpairs the one device `prefix` names, as [`revoke`] does.
    pub fn revoke(&self, prefix: &str) -> io::Result<Option<PublicKey>> {
        revoke(self.store()?, prefix)
    }

    /// Replaces the pending invite with a fresh one valid for [`INVITE_TTL`].
    pub fn create_invite(&self) -> io::Result<Invite> {
        self.store()?;
        let invite = Invite {
            secret: Secret::generate()?,
            expires_at: now() + INVITE_TTL.as_secs(),
            code: Some(PairingCode::generate()?),
            failures: 0,
        };
        *self.pending() = Some(invite.clone());
        Ok(invite)
    }

    /// A new code for the pending Invite, while it is still the one `secret` names: Condr
    /// Cloud found the old code's slot taken (ADR 0098).
    pub fn redraw_code(&self, secret: &Secret) -> io::Result<Option<PairingCode>> {
        let code = PairingCode::generate()?;
        let mut pending = self.pending();
        Ok(pending
            .as_mut()
            .filter(|invite| invite.secret == *secret && invite.code.is_some())
            .map(|invite| {
                invite.code = Some(code.clone());
                code
            }))
    }

    /// Where the pending Invite's code stands.
    pub fn code_status(&self) -> CodeStatus {
        match &*self.pending() {
            Some(invite) if invite.expires_at > now() => match &invite.code {
                Some(code) => CodeStatus::Open(code.clone()),
                None => CodeStatus::Retired,
            },
            _ => CodeStatus::Gone,
        }
    }

    /// Records one exchange for `code`, checked under the Invite's lock so concurrent
    /// exchanges together get no more than [`CODE_TRIES`] wrong tries. `confirmed` is
    /// whether the exchange's confirmation proved the code.
    pub fn try_code(&self, code: &PairingCode, confirmed: bool) -> CodeTry {
        let mut pending = self.pending();
        let Some(invite) = pending.as_mut().filter(|invite| invite.expires_at > now()) else {
            return CodeTry::Gone;
        };
        match &invite.code {
            None => return CodeTry::Retired,
            Some(current) if current != code => return CodeTry::Gone,
            Some(_) if confirmed => return CodeTry::Redeemed(invite.secret.clone()),
            Some(_) => {}
        }
        invite.failures += 1;
        if invite.failures < CODE_TRIES {
            return CodeTry::Wrong;
        }
        invite.code = None;
        drop(pending);
        tracing::warn!("a pairing code was retired after {CODE_TRIES} wrong tries");
        self.release_code();
        CodeTry::Retired
    }

    /// Calls `release` whenever a pairing code is spent or retired.
    pub(crate) fn on_code_released(&self, release: impl Fn() + Send + Sync + 'static) {
        *self
            .code_released
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(release));
    }

    fn release_code(&self) {
        let release = self
            .code_released
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(release) = release {
            release();
        }
    }

    /// The invite slot; one that expired still sits in it, and is no longer redeemable.
    fn pending(&self) -> std::sync::MutexGuard<'_, Option<Invite>> {
        self.invite
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether `remote` may connect without an invite, as of the store on disk right now.
    pub fn is_authorized(&self, remote: &PublicKey) -> io::Result<bool> {
        if self.always_authorized.contains(remote) {
            return Ok(true);
        }
        let Some(store) = &self.store else {
            return Ok(false);
        };
        Ok(read_authorized(store)?
            .iter()
            .any(|client| client.key == *remote))
    }

    /// The paired Devices that last said `push` in `Hello` (ADR 0047), as the store on disk
    /// lists them right now.
    pub(crate) fn push_recipients(&self) -> io::Result<Vec<PublicKey>> {
        let Some(store) = &self.store else {
            return Ok(Vec::new());
        };
        Ok(read_authorized(store)?
            .into_iter()
            .filter(|client| client.push)
            .map(|client| client.key)
            .collect())
    }

    /// Notes that `remote` connected now under `name`, so a device renamed since it paired
    /// is listed by its new name, and whether it takes pushes (ADR 0047); an empty name
    /// keeps the old one, and a device the store does not list is ignored.
    pub fn record_seen(&self, remote: &PublicKey, name: &str, push: bool) -> io::Result<()> {
        let Some(store) = &self.store else {
            return Ok(());
        };
        with_store_lock(store, || {
            let mut clients = read_authorized(store)?;
            let Some(client) = clients.iter_mut().find(|client| client.key == *remote) else {
                return Ok(());
            };
            client.last_seen = now();
            client.push = push;
            let name = single_spaced(name);
            if !name.is_empty() {
                client.name = name;
            }
            write_authorized(store, &clients)
        })
    }

    /// Records `remote` as paired, provided `invite` is still the pending one: the first
    /// device to finish wins, and a stale invite cannot consume a newer one.
    pub(crate) fn complete_pairing(
        &self,
        remote: PublicKey,
        name: &str,
        invite: &Secret,
    ) -> io::Result<()> {
        let store = self.store()?;
        // Held to the end, so the first device to finish wins.
        let mut pending = self.pending();
        if pending
            .as_ref()
            .is_none_or(|current| current.secret != *invite || current.expires_at <= now())
        {
            return Err(rejected("invite already used or expired"));
        }
        with_store_lock(store, || {
            let mut clients = read_authorized(store)?;
            if !clients.iter().any(|client| client.key == remote) {
                let paired_at = now();
                clients.push(AuthorizedClient {
                    key: remote,
                    paired_at,
                    last_seen: paired_at,
                    name: single_spaced(name),
                    push: false,
                });
                write_authorized(store, &clients)?;
            }
            Ok(())
        })?;
        *pending = None;
        drop(pending);
        self.release_code();
        Ok(())
    }
}

/// What the Noise responder and the Peer-to-peer endpoint ask of this machine's store.
impl Authority for ServerIdentity {
    fn device_key(&self) -> io::Result<DeviceKey> {
        Ok(self.key.clone())
    }

    fn is_authorized(&self, device: &PublicKey) -> io::Result<bool> {
        ServerIdentity::is_authorized(self, device)
    }

    fn pending_invite(&self) -> io::Result<Option<Secret>> {
        Ok(self
            .pending()
            .as_ref()
            .filter(|invite| invite.expires_at > now())
            .map(|invite| invite.secret.clone()))
    }

    fn complete_pairing(&self, device: PublicKey, name: &str, invite: &Secret) -> io::Result<()> {
        ServerIdentity::complete_pairing(self, device, name, invite)
    }

    fn record_seen(&self, device: &PublicKey, name: &str, push: bool) -> io::Result<()> {
        ServerIdentity::record_seen(self, device, name, push)
    }
}

/// A device's name on one line, as the authorized list stores it.
fn single_spaced(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The identity directory's identity, loaded on first use: a Server that neither listens on
/// TCP nor accepts Peer-to-peer reads it only when a local Client first asks it to dial
/// (ADR 0025).
#[derive(Default)]
pub(crate) struct LazyIdentity(Mutex<Option<Arc<ServerIdentity>>>);

impl LazyIdentity {
    /// One already loaded, such as the identity a TCP listener answers with.
    pub(crate) fn loaded(identity: Arc<ServerIdentity>) -> Self {
        Self(Mutex::new(Some(identity)))
    }

    pub(crate) fn get(&self) -> io::Result<Arc<ServerIdentity>> {
        let mut identity = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(identity) = &*identity {
            return Ok(Arc::clone(identity));
        }
        let loaded = Arc::new(ServerIdentity::load_or_create(&identity_directory()?)?);
        *identity = Some(Arc::clone(&loaded));
        Ok(loaded)
    }
}

impl Authority for LazyIdentity {
    fn device_key(&self) -> io::Result<DeviceKey> {
        self.get()?.device_key()
    }

    fn is_authorized(&self, device: &PublicKey) -> io::Result<bool> {
        self.get()?.is_authorized(device)
    }

    fn pending_invite(&self) -> io::Result<Option<Secret>> {
        Authority::pending_invite(&*self.get()?)
    }

    fn complete_pairing(&self, device: PublicKey, name: &str, invite: &Secret) -> io::Result<()> {
        self.get()?.complete_pairing(device, name, invite)
    }

    fn record_seen(&self, device: &PublicKey, name: &str, push: bool) -> io::Result<()> {
        self.get()?.record_seen(device, name, push)
    }
}

impl fmt::Debug for ServerIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerIdentity")
            .field("public_key", &self.key.public())
            .field("store", &self.store)
            .field("always_authorized", &self.always_authorized)
            .finish()
    }
}

/// Where this host keeps `device-key`, the authorized list and the invite: the data
/// directory, which no dotfiles repository or roaming profile carries off (ADR 0033).
/// Releases up to 0.1.13 kept the paired devices as lines in `authorized-clients`, which
/// is converted to `authorized-clients.json` the first time anything asks.
pub fn identity_directory() -> io::Result<PathBuf> {
    let directory = condr_core::data_directory().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "no data directory is available; set CONDR_DATA_DIR",
        )
    })?;
    // compat(0.1.13): releases up to 0.1.13 kept the paired devices as lines in
    // `authorized-clients`. Delete this call, `convert_legacy_list`,
    // `parse_legacy_authorized`, `LEGACY_AUTHORIZED_FILE` and their tests once those
    // installs no longer update in place (ADR 0047). A failed conversion leaves the old
    // file for the next opener rather than failing a GUI that only wants its device key.
    if let Err(error) = convert_legacy_list(&directory) {
        tracing::warn!(%error, "could not convert authorized-clients");
    }
    Ok(directory)
}

/// compat(0.1.13): goes with the call in `identity_directory`.
///
/// Converts `authorized-clients` to `authorized-clients.json` when only the old file is
/// there, and deletes it once the new one is written.
fn convert_legacy_list(directory: &Path) -> io::Result<()> {
    let legacy = directory.join(LEGACY_AUTHORIZED_FILE);
    let pending = || legacy.exists() && !directory.join(AUTHORIZED_FILE).exists();
    if !pending() {
        return Ok(());
    }
    with_store_lock(directory, || {
        if !pending() {
            return Ok(());
        }
        let clients = parse_legacy_authorized(&fs::read_to_string(&legacy)?)?;
        write_authorized(directory, &clients)?;
        fs::remove_file(&legacy)?;
        tracing::info!(
            devices = clients.len(),
            "converted authorized-clients to authorized-clients.json"
        );
        Ok(())
    })
}

/// compat(0.1.13): goes with `convert_legacy_list`.
///
/// The `key paired-at last-seen name` lines of `authorized-clients`, keys in hex.
fn parse_legacy_authorized(text: &str) -> io::Result<Vec<AuthorizedClient>> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let malformed = || {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("malformed authorized-clients line: {line}"),
                )
            };
            let mut fields = line.splitn(4, ' ');
            let (Some(key), Some(paired_at), Some(last_seen), Some(name)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(malformed());
            };
            Ok(AuthorizedClient {
                key: PublicKey::parse_hex(key)?,
                name: name.to_owned(),
                paired_at: paired_at.parse().map_err(|_| malformed())?,
                last_seen: last_seen.parse().map_err(|_| malformed())?,
                push: false,
            })
        })
        .collect()
}

/// How a GUI introduces itself in `Hello`, and so how a paired device is listed: the
/// host name, or `condr` when the system does not report one.
pub fn device_name() -> String {
    #[cfg(windows)]
    let host = std::env::var("COMPUTERNAME").ok();
    #[cfg(unix)]
    let host = nix::unistd::gethostname()
        .ok()
        .map(|name| name.to_string_lossy().into_owned());
    host.map(|host| host.trim().to_owned())
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| "condr".to_owned())
}

/// This machine's one key, which its GUI and CLI present to TCP Servers and its own
/// Server answers with; `ServerIdentity::load_or_create` reads the same file.
pub fn load_device_key(directory: &Path) -> io::Result<DeviceKey> {
    load_or_create_key(&directory.join(DEVICE_KEY_FILE))
}

/// What a new device might dial for a TCP Invite listening on `listen`, most likely first
/// (ADR 0040). A listener bound to one address is reached at that address. One bound to
/// every address is reached at one of this machine's: the default route's first, then
/// its `.local` name, which outlives the address a DHCP lease gives, then the rest, of
/// the families the listener takes. An address in 198.18.0.0/15, the benchmarking range
/// (RFC 2544) that proxies in TUN mode give their own interface and route through, is
/// never offered: no other device reaches it.
pub fn invite_hosts(listen: std::net::SocketAddr) -> Vec<String> {
    order_invite_hosts(
        listen.ip(),
        default_route_address(),
        &device_name(),
        &netwatch::ip::LocalAddresses::new().regular,
    )
}

fn order_invite_hosts(
    listen: std::net::IpAddr,
    route: Option<std::net::IpAddr>,
    name: &str,
    local: &[std::net::IpAddr],
) -> Vec<String> {
    if !listen.is_unspecified() {
        return vec![listen.to_string()];
    }
    // An IPv4 listener takes no IPv6 connection; `::` usually takes both.
    let takes = |ip: &std::net::IpAddr| {
        (listen.is_ipv6() || ip.is_ipv4())
            && !matches!(ip, std::net::IpAddr::V4(v4) if v4.octets()[0] == 198 && v4.octets()[1] & 0xfe == 18)
    };
    let mut hosts: Vec<String> = Vec::new();
    let mut push = |host: String| {
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    };
    if let Some(route) = route.filter(takes) {
        push(route.to_string());
    }
    if name.ends_with(".local") {
        push(name.to_owned());
    }
    for ip in local.iter().filter(|ip| takes(ip)) {
        push(ip.to_string());
    }
    hosts
}

/// The IPv4 address this machine sends from on its default route: connecting a UDP
/// socket picks it from the routing table without sending anything.
fn default_route_address() -> Option<std::net::IpAddr> {
    let socket = std::net::UdpSocket::bind((std::net::Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // TEST-NET-1 (RFC 5737): routed like any public address, never answered.
    socket
        .connect((std::net::Ipv4Addr::new(192, 0, 2, 1), 9))
        .ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then_some(ip)
}

/// The paired devices in `authorized-clients.json`, none when the file is missing.
pub fn read_authorized(directory: &Path) -> io::Result<Vec<AuthorizedClient>> {
    let text = match fs::read_to_string(directory.join(AUTHORIZED_FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    serde_json::from_str(&text).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("malformed {AUTHORIZED_FILE}: {error}"),
        )
    })
}

/// Removes the unique client matching `prefix` and returns its full key.
/// Ambiguity leaves the store untouched; an unmatched prefix returns `None`.
/// This refuses their next handshake; the running Server's `ServerAdminCommand::Revoke`
/// also closes the connections they hold now.
pub fn revoke(directory: &Path, prefix: &str) -> io::Result<Option<PublicKey>> {
    with_store_lock(directory, || {
        let mut clients = read_authorized(directory)?;
        let mut matches = clients
            .iter()
            .filter(|client| client.key.matches_prefix(prefix));
        let Some(key) = matches.next().map(|client| client.key) else {
            return Ok(None);
        };
        if matches.next().is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "ambiguous device prefix; use a longer fingerprint",
            ));
        }
        clients.retain(|client| client.key != key);
        write_authorized(directory, &clients)?;
        Ok(Some(key))
    })
}

fn write_authorized(directory: &Path, clients: &[AuthorizedClient]) -> io::Result<()> {
    let mut text = serde_json::to_string_pretty(clients)?;
    text.push('\n');
    fs::create_dir_all(directory)?;
    let target = crate::persistence::resolve_write_target(&directory.join(AUTHORIZED_FILE));
    atomicwrites::AtomicFile::new(&target, atomicwrites::AllowOverwrite)
        .write(|file| file.write_all(text.as_bytes()))
        .map_err(|error| match error {
            atomicwrites::Error::Internal(error) | atomicwrites::Error::User(error) => error,
        })
}

/// Serializes read-modify-write cycles between the running Server and the CLI.
fn with_store_lock<T>(directory: &Path, f: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    fs::create_dir_all(directory)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(LOCK_FILE))?;
    lock.lock()?;
    let result = f();
    let _ = lock.unlock();
    result
}

/// Reads a secret file, `None` when absent. On Unix a file readable by others is refused
/// rather than trusted, since a leaked key must be replaced, not reused.
pub(super) fn read_secret_file(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = fs::metadata(path)?.permissions().mode() & 0o077;
                if mode != 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!(
                            "{} is readable by other users (mode {:o}); make it 0600 or delete it",
                            path.display(),
                            fs::metadata(path)?.permissions().mode() & 0o777
                        ),
                    ));
                }
            }
            Ok(Some(text))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Creates `path` owner-only and refuses to overwrite an existing file. The permissions
/// are set at creation, so no one can open the file before they apply.
pub(super) fn write_secret_file(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    #[cfg(unix)]
    let mut file: File = {
        use std::os::unix::fs::OpenOptionsExt as _;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?
    };
    #[cfg(windows)]
    let mut file: File = windows::create_owner_only(path)?;
    file.write_all(text.as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()
}

pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// The DACL of the secret files on Windows: the one the local endpoint uses, generic all
/// for the owner and LocalSystem, protected so the directory's entries are not inherited.
/// A directory under the profile hands down more than the user (an installer's sandbox
/// group, for instance), and a key readable by another account is a key to every paired
/// Server.
#[cfg(windows)]
#[allow(unsafe_code)] // Setting a file's DACL has no safe wrapper.
mod windows {
    use super::*;
    use interprocess::os::windows::security_descriptor::{
        AsSecurityDescriptor as _, SecurityDescriptor,
    };
    use std::os::windows::io::FromRawHandle as _;
    use windows_sys::Win32::Foundation::{GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::{CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL};

    fn owner_only() -> io::Result<SecurityDescriptor> {
        let sddl = widestring::U16CString::from_str("D:P(A;;GA;;;OW)(A;;GA;;;SY)")
            .map_err(io::Error::other)?;
        SecurityDescriptor::deserialize(&sddl)
    }

    fn wide(path: &Path) -> io::Result<widestring::U16CString> {
        widestring::U16CString::from_os_str(path.as_os_str()).map_err(io::Error::other)
    }

    /// Creates `path` for writing with the owner-only DACL, failing with `AlreadyExists`
    /// when it is there, as `OpenOptions::create_new` does. `std` cannot pass security
    /// attributes to `CreateFileW`, and setting them after creation would leave a moment
    /// in which another account can open the file.
    pub(super) fn create_owner_only(path: &Path) -> io::Result<File> {
        let descriptor = owner_only()?;
        let mut attributes = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.as_sd().cast_mut(),
            bInheritHandle: 0,
        };
        let name = wide(path)?;
        // SAFETY: `name` is NUL-terminated and `attributes` points at `descriptor`; all
        // three outlive the call, which copies what it needs.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE,
                0,
                &raw mut attributes,
                CREATE_NEW,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a fresh handle this process owns and nothing else closes.
        Ok(unsafe { File::from_raw_handle(handle) })
    }
}

#[cfg(test)]
mod tests;
