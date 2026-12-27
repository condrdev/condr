//! Pairing codes (ADR 0098): the exchange over Direct and Peer-to-peer, wrong tries, and
//! the slot Condr Cloud keeps.

use super::*;
use crate::noise::{self, ServerIdentity};
use condr_client::PairingError;
use condr_client::p2p::{Accept, MemoryLookup, Network, P2pNode};
use condr_client::{DeviceKey, PairingCode};
use condr_core::ProxySetting;
use condr_core::protocol::{ClientHandshake, Hello, Welcome};
use condr_host::{CodeRoute, redeem_code};
use std::io::{BufRead as _, Read as _};

/// A Server with a store and a Direct listener, the way `ServerAdmin::Invite` finds it.
struct Paired {
    directory: std::path::PathBuf,
    handle: ServerHandle,
    address: std::net::SocketAddr,
    thread: thread::JoinHandle<io::Result<()>>,
}

impl Paired {
    fn start(tag: &str) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "condr-pairing-{tag}-{}-{}",
            std::process::id(),
            unique_suffix()
        ));
        let identity = ServerIdentity::load_or_create(&directory).unwrap();
        let server = BoundServer::bind(
            ServerConfig::ephemeral(directory.join("condr.sock"))
                .with_listen("127.0.0.1:0".parse().unwrap())
                .with_identity(identity),
        )
        .unwrap();
        let handle = server.handle();
        let address = server.local_addr().unwrap().unwrap();
        let thread = thread::spawn(move || server.run());
        Self {
            directory,
            handle,
            address,
            thread,
        }
    }

    fn identity(&self) -> Arc<ServerIdentity> {
        let identity = Arc::clone(&self.handle.state.lock().unwrap().identity);
        identity.get().unwrap()
    }

    fn direct(&self) -> CodeRoute {
        CodeRoute::Direct(self.address.to_string())
    }

    fn stop(self) {
        self.handle.stop();
        self.thread.join().unwrap().unwrap();
        let _ = std::fs::remove_dir_all(self.directory);
    }
}

/// The same slot with another password half: a guess that found the Device.
fn wrong(code: &PairingCode) -> PairingCode {
    let rest = if code.as_str().ends_with("2222") {
        "3333"
    } else {
        "2222"
    };
    PairingCode::parse(&format!("{}{rest}", code.slot())).unwrap()
}

fn refusal(result: Result<String, PairingError>) -> Refusal {
    match result {
        Err(PairingError::Refused(refusal)) => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_code_hands_over_its_link_over_direct_and_peer_to_peer_and_one_use_spends_both() {
    let server = Paired::start("transports");
    let identity = server.identity();
    let device_key = DeviceKey::generate().unwrap();

    // Direct: the link the code stands for pairs exactly as the pasted one.
    let invite = identity.create_invite().unwrap();
    let code = invite.code.clone().unwrap();
    let link = redeem_code(&code, &server.direct()).unwrap();
    assert_eq!(
        link,
        format!(
            "tcp://{}.{}@{}",
            identity.public_key(),
            invite.secret.encode(),
            server.address
        )
    );
    let endpoint = Endpoint::parse(&link, Some(&device_key)).unwrap();
    drop(ClientConnection::connect_overview(&endpoint, Hello::new("laptop")).unwrap());
    assert_eq!(noise::read_authorized(&server.directory).unwrap().len(), 1);
    assert_eq!(
        refusal(redeem_code(&code, &server.direct())),
        Refusal::CodeGone,
        "pairing spent the Invite, and its code with it"
    );

    // Peer-to-peer, as the Companion does it: dial the Device, exchange, dial again with
    // the Invite.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let lookup = MemoryLookup::new();
    let (state, stop, lifecycle) = (
        Arc::clone(&server.handle.state),
        Arc::clone(&server.handle.stop),
        Arc::clone(&server.handle.lifecycle),
    );
    let accept: Accept = Box::new(move |stream| {
        let (state, stop, lifecycle) = (
            Arc::clone(&state),
            Arc::clone(&stop),
            Arc::clone(&lifecycle),
        );
        thread::spawn(move || {
            handle_client(EndpointStream::P2p(stream), 99, state, stop, lifecycle)
        });
        Ok(())
    });
    let node = |key: Arc<dyn condr_client::Authority>, accept| {
        P2pNode::new(
            runtime.handle().clone(),
            key,
            Network::Loopback(lookup.clone()),
            ProxySetting::default(),
            accept,
        )
    };
    let server_node = node(identity.clone(), Some(accept));
    server_node.start().unwrap();
    let phone = node(Arc::new(DeviceKey::generate().unwrap()), None);

    let invite = identity.create_invite().unwrap();
    let code = invite.code.clone().unwrap();
    let mut stream = phone.dial(identity.public_key(), None).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10)));
    let (device, secret) = condr_client::pairing::redeem(&mut stream, &code).unwrap();
    assert_eq!((device, &secret), (identity.public_key(), &invite.secret));
    let mut paired = phone.dial(device, Some(&secret)).unwrap();
    paired.set_read_timeout(Some(Duration::from_secs(10)));
    condr_core::protocol::write_message(&mut paired, &ClientHandshake::Hello(Hello::new("phone")))
        .unwrap();
    let welcome: Welcome = condr_core::protocol::read_message(&mut paired).unwrap();
    assert_eq!(welcome.refusal, None);
    assert_eq!(noise::read_authorized(&server.directory).unwrap().len(), 2);
    assert_eq!(
        refusal(redeem_code(&code, &server.direct())),
        Refusal::CodeGone,
        "a code spent over Peer-to-peer is refused over Direct"
    );

    for node in [server_node, phone] {
        node.close();
    }
    server.stop();
}

#[test]
fn five_wrong_codes_retire_the_code_while_its_link_still_pairs() {
    let server = Paired::start("tries");
    let identity = server.identity();
    let invite = identity.create_invite().unwrap();
    let code = invite.code.clone().unwrap();

    // An exchange abandoned before its confirmation reveals nothing, so it costs no try.
    let mut abandoned = Abandoning(std::net::TcpStream::connect(server.address).unwrap(), false);
    abandoned
        .0
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    abandoned.0.write_all(&[0, 0]).unwrap();
    assert!(matches!(
        condr_client::pairing::redeem(&mut abandoned, &wrong(&code)),
        Err(PairingError::Io(_))
    ));
    drop(abandoned);

    let guess = wrong(&code);
    for _ in 1..noise::CODE_TRIES {
        assert_eq!(
            refusal(redeem_code(&guess, &server.direct())),
            Refusal::CodeWrong
        );
    }
    assert_eq!(
        refusal(redeem_code(&guess, &server.direct())),
        Refusal::CodeRetired,
        "the fifth wrong try retires the code"
    );
    assert_eq!(
        refusal(redeem_code(&code, &server.direct())),
        Refusal::CodeRetired,
        "even the right code"
    );

    let mut tcp = TcpEndpoint::at(
        server.address,
        identity.public_key(),
        DeviceKey::generate().unwrap(),
    );
    tcp.invite = Some(invite.secret);
    drop(ClientConnection::connect_overview(&Endpoint::tcp(tcp), Hello::new("laptop")).unwrap());
    assert_eq!(noise::read_authorized(&server.directory).unwrap().len(), 1);
    server.stop();
}

/// A Client that leaves after the Server's SPAKE2 message: its second frame fails.
struct Abandoning(std::net::TcpStream, bool);

impl io::Read for Abandoning {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl io::Write for Abandoning {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if self.1 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.0.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.1 = true;
        Ok(())
    }
}

type Request = (String, String);

/// Condr Cloud's `/api/pairing` on a local port: each request takes the next reply of
/// `script` as the JSON body, and is recorded as its head and body.
fn cloud(script: Vec<&'static str>) -> (String, mpsc::Receiver<Request>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let script = Arc::new(Mutex::new(script.into_iter()));
    let (requests, received) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let (Ok(mut stream), requests, script) =
                (stream, requests.clone(), Arc::clone(&script))
            else {
                return;
            };
            thread::spawn(move || {
                let mut reader = io::BufReader::new(stream.try_clone().unwrap());
                loop {
                    let mut head = String::new();
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                        if line == "\r\n" {
                            break;
                        }
                        head.push_str(&line);
                    }
                    let length = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse().unwrap())
                        })
                        .unwrap_or(0);
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let reply = script.lock().unwrap().next().unwrap_or(r#"{"code":"200"}"#);
                    let _ = requests.send((head, String::from_utf8(body).unwrap()));
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{reply}",
                        reply.len()
                    );
                }
            });
        }
    });
    (url, received)
}

#[test]
fn a_taken_slot_draws_another_code_and_a_spent_code_releases_its_slot() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let (url, requests) = cloud(vec![r#"{"code":"409"}"#, r#"{"code":"200"}"#]);
    // Pairing completes into a store, so the identity has one.
    let directory = std::env::temp_dir().join(format!(
        "condr-pairing-slots-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let stored = ServerIdentity::load_or_create(&directory).unwrap();
    let identity = Arc::new(crate::noise::LazyIdentity::loaded(Arc::new(stored)));
    let slots = crate::server::pairing::Slots::start(
        runtime.handle(),
        url,
        Arc::clone(&identity),
        &ProxySetting::default(),
    )
    .unwrap();
    let server = identity.get().unwrap();
    crate::server::pairing::release_slots_on_change(&server, &slots);
    let invite = server.create_invite().unwrap();
    let first = invite.code.clone().unwrap();
    let (code, registered) = crate::server::pairing::register_code(&server, &slots, &invite);
    let code = code.unwrap();
    assert!(registered);
    assert_ne!(code, first, "the taken slot's code was redrawn");
    assert_eq!(server.code_status(), noise::CodeStatus::Open(code.clone()));

    let (head, body) = requests.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(head.starts_with("PUT /api/pairing HTTP/1.1\r\n"), "{head}");
    assert!(
        head.to_ascii_lowercase().contains("authorization: condr "),
        "{head}"
    );
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["slot"], first.slot());
    assert!(body["ttl"].as_u64().unwrap() <= noise::INVITE_TTL.as_secs());
    let (_, body) = requests.recv_timeout(Duration::from_secs(5)).unwrap();
    let body: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["slot"], code.slot());

    server
        .complete_pairing(
            DeviceKey::generate().unwrap().public(),
            "laptop",
            &invite.secret,
        )
        .unwrap();
    let (head, _) = requests.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        head.starts_with("DELETE /api/pairing HTTP/1.1\r\n"),
        "{head}"
    );
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_registration_that_fails_is_tried_again_within_the_budget() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    // A cut-off answer, as a proxy gave on the first request after a start.
    let (url, requests) = cloud(vec!["{", r#"{"code":"200"}"#]);
    let directory = std::env::temp_dir().join(format!(
        "condr-pairing-retry-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let stored = ServerIdentity::load_or_create(&directory).unwrap();
    let identity = Arc::new(crate::noise::LazyIdentity::loaded(Arc::new(stored)));
    let slots = crate::server::pairing::Slots::start(
        runtime.handle(),
        url,
        Arc::clone(&identity),
        &ProxySetting::default(),
    )
    .unwrap();
    let server = identity.get().unwrap();
    let invite = server.create_invite().unwrap();
    let (code, registered) = crate::server::pairing::register_code(&server, &slots, &invite);
    assert!(registered, "the second try registers the code");
    assert_eq!(code, invite.code, "a failed request keeps the code");
    for _ in 0..2 {
        let (head, _) = requests.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(head.starts_with("PUT /api/pairing HTTP/1.1\r\n"), "{head}");
    }
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn a_slot_lookup_finds_the_device_or_says_none_holds_it() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let device = DeviceKey::generate().unwrap().public();
    let found = format!(r#"{{"code":"200","device":"{device}"}}"#).leak();
    let (url, requests) = cloud(vec![found, r#"{"code":"404"}"#]);
    let slots = crate::server::pairing::Slots::start(
        runtime.handle(),
        url,
        Arc::new(crate::noise::LazyIdentity::loaded(Arc::new(
            ServerIdentity::ephemeral().unwrap(),
        ))),
        &ProxySetting::default(),
    )
    .unwrap();
    assert_eq!(slots.resolve("K7QF").unwrap(), Some(device));
    let (head, _) = requests.recv().unwrap();
    assert!(
        head.starts_with("GET /api/pairing/K7QF HTTP/1.1\r\n"),
        "{head}"
    );
    assert!(
        !head.to_ascii_lowercase().contains("authorization"),
        "a lookup names no Device: {head}"
    );
    assert_eq!(slots.resolve("K7QF").unwrap(), None);
}

#[test]
fn a_failed_lookup_says_why() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    // A port nothing listens on: reqwest's own message stops at "error sending request".
    let closed = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let slots = crate::server::pairing::Slots::start(
        runtime.handle(),
        format!("http://{closed}"),
        Arc::new(crate::noise::LazyIdentity::loaded(Arc::new(
            ServerIdentity::ephemeral().unwrap(),
        ))),
        &ProxySetting {
            mode: condr_core::ProxyMode::None,
            url: String::new(),
        },
    )
    .unwrap();
    let error = slots.resolve("K7QF").unwrap_err().to_string();
    // The system's words for it, in its language.
    let refused = std::net::TcpStream::connect(closed)
        .unwrap_err()
        .to_string();
    assert!(error.contains(&refused), "{error}");
}
