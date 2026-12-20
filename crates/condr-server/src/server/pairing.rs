//! Pairing codes (ADR 0098): the slot Condr Cloud finds this Device by, the lookup a local
//! `Tunnel` asks for, and the Server's side of a code's exchange.

use super::*;
use crate::noise::{CodeStatus, CodeTry, LazyIdentity, ServerIdentity};
use condr_client::pairing::Responder;
use condr_client::{Authority, PairingCode, PublicKey};
use condr_core::ProxySetting;

/// How long registering a slot may take, retries for a taken slot included; past it the
/// Invite shows without a code that works on its own.
pub(super) const REGISTER_BUDGET: Duration = condr_client::cloud::TIMEOUT;

/// The wait before a registration that failed is tried again.
const REGISTER_RETRY_PAUSE: Duration = Duration::from_millis(500);

/// Condr Cloud's `/api/pairing`, signed as this machine's Device.
pub(super) struct Slots {
    client: reqwest::Client,
    base_url: String,
    identity: Arc<LazyIdentity>,
    runtime: tokio::runtime::Handle,
}

/// Condr Cloud's answer: HTTP 200 with the outcome in `code` (ADR 0047).
#[derive(serde::Deserialize)]
struct Reply {
    code: String,
    #[serde(default)]
    device: Option<String>,
}

impl Slots {
    pub(super) fn start(
        runtime: &tokio::runtime::Handle,
        base_url: String,
        identity: Arc<LazyIdentity>,
        proxy: &ProxySetting,
    ) -> io::Result<Arc<Self>> {
        let client = condr_host::http::client(reqwest::Client::builder(), proxy)?;
        Ok(Arc::new(Self {
            client,
            base_url,
            identity,
            runtime: runtime.clone(),
        }))
    }

    /// Records `code`'s slot for this Device for `ttl` seconds: `false` when another
    /// Device holds it.
    fn register(&self, code: &PairingCode, ttl: u64, timeout: Duration) -> io::Result<bool> {
        let body = serde_json::json!({ "slot": code.slot(), "ttl": ttl });
        let request = self
            .signed(self.client.put(format!("{}/api/pairing", self.base_url)))?
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string())
            .timeout(timeout);
        match self.send(request)?.code.as_str() {
            "200" => Ok(true),
            "409" => Ok(false),
            code => Err(io::Error::other(format!("Condr Cloud answered {code}"))),
        }
    }

    /// Forgets this Device's slot, in the background: a slot left behind expires anyway.
    fn release(self: &Arc<Self>) {
        let request =
            match self.signed(self.client.delete(format!("{}/api/pairing", self.base_url))) {
                Ok(request) => request.timeout(condr_client::cloud::TIMEOUT),
                Err(error) => {
                    tracing::warn!("cannot release the pairing code's slot: {error}");
                    return;
                }
            };
        self.runtime.spawn(async move {
            if let Err(error) = request.send().await {
                tracing::warn!(
                    "cannot release the pairing code's slot: {}",
                    condr_host::http::describe(&error)
                );
            }
        });
    }

    /// The Device holding `slot`, or `None` when no Device does.
    pub(super) fn resolve(&self, slot: &str) -> io::Result<Option<PublicKey>> {
        let request = self
            .client
            .get(format!("{}/api/pairing/{slot}", self.base_url))
            .header("API-Version", "1")
            .timeout(condr_client::cloud::TIMEOUT);
        let reply = self.send(request)?;
        match (reply.code.as_str(), reply.device) {
            ("200", Some(device)) => PublicKey::parse(&device).map(Some),
            ("404", _) => Ok(None),
            (code, _) => Err(io::Error::other(format!("Condr Cloud answered {code}"))),
        }
    }

    fn signed(&self, request: reqwest::RequestBuilder) -> io::Result<reqwest::RequestBuilder> {
        let key = self.identity.device_key()?;
        let issued_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        Ok(request.header("API-Version", "1").header(
            reqwest::header::AUTHORIZATION,
            format!(
                "Condr {}",
                condr_client::cloud::token(&key, &self.base_url, issued_at)
            ),
        ))
    }

    /// Sends from a Client's thread, which is outside the runtime.
    fn send(&self, request: reqwest::RequestBuilder) -> io::Result<Reply> {
        let failed = |error: reqwest::Error| io::Error::other(condr_host::http::describe(&error));
        self.runtime.block_on(async move {
            let response = request.send().await.map_err(failed)?;
            if !response.status().is_success() {
                return Err(io::Error::other(format!(
                    "Condr Cloud answered HTTP {}",
                    response.status()
                )));
            }
            let bytes = response.bytes().await.map_err(failed)?;
            serde_json::from_slice::<Reply>(&bytes).map_err(io::Error::other)
        })
    }
}

/// Starts telling Condr Cloud when a code is spent or retired, so it forgets the slot.
pub(super) fn release_slots_on_change(identity: &ServerIdentity, slots: &Arc<Slots>) {
    let slots = Arc::clone(slots);
    identity.on_code_released(move || slots.release());
}

/// Registers the new Invite's code with Condr Cloud, drawing another code while its slot
/// is taken and trying again after a request that failed, within [`REGISTER_BUDGET`]. Returns the code to show and whether a Device
/// with only its code will find this one.
pub(super) fn register_code(
    identity: &ServerIdentity,
    slots: &Slots,
    invite: &crate::noise::Invite,
) -> (Option<PairingCode>, bool) {
    let Some(mut code) = invite.code.clone() else {
        return (None, false);
    };
    let deadline = Instant::now() + REGISTER_BUDGET;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let ttl = invite.expires_in().max(1);
        if remaining.is_zero() {
            tracing::warn!("pairing code not registered: Condr Cloud took too long");
            return (Some(code), false);
        }
        match slots.register(&code, ttl, remaining) {
            Ok(true) => return (Some(code), true),
            Ok(false) => match identity.redraw_code(&invite.secret) {
                Ok(Some(redrawn)) => code = redrawn,
                // The Invite was replaced or retired meanwhile; the new one registers its own.
                Ok(None) | Err(_) => return (Some(code), false),
            },
            // A dropped connection or a cut-off answer, often a proxy's on the first request
            // after a start: the `PUT` only replaces this Device's own slot, so it is tried
            // again while the budget lasts.
            Err(error) => {
                if deadline.saturating_duration_since(Instant::now()) <= REGISTER_RETRY_PAUSE {
                    tracing::warn!("pairing code not registered with Condr Cloud: {error}");
                    return (Some(code), false);
                }
                tracing::debug!("registering the pairing code again: {error}");
                std::thread::sleep(REGISTER_RETRY_PAUSE);
            }
        }
    }
}

/// The Server's side of a code's exchange (ADR 0098), from the Client's SPAKE2 message:
/// answers with its own, checks the confirmation and sends the sealed Device id and
/// Invite, or refuses. Every outcome ends the connection; an exchange abandoned before
/// its confirmation is not a wrong try.
pub(super) fn answer_code<S: io::Read + io::Write>(
    stream: &mut S,
    spake: &[u8],
    state: &Arc<Mutex<RuntimeState>>,
) {
    let (server_id, session_id, identity) = {
        let state = state.lock().or_abort();
        (
            state.server_id,
            state.session_id,
            Arc::clone(&state.identity),
        )
    };
    let mut send = |stream: &mut S, refusal: Option<Refusal>, pairing: Option<PairingStep>| {
        let mut welcome = Welcome::new(server_id, session_id, refusal, condr_host::device_name());
        welcome.pairing = pairing;
        condr_core::protocol::write_message(stream, &welcome).map_err(|error| {
            tracing::debug!("pairing code answer not sent: {error}");
        })
    };
    let last = match identity.get() {
        Ok(identity) => exchange(stream, spake, &identity, &mut send),
        Err(error) => {
            tracing::warn!("pairing code refused: no identity: {error}");
            Some((Some(Refusal::CodeGone), None))
        }
    };
    let Some((refusal, pairing)) = last else {
        return;
    };
    if send(stream, refusal, pairing).is_ok() {
        // The Client closes once it has read the last frame; leaving first could drop
        // it in flight on a Peer-to-peer connection.
        let _ = stream.read(&mut [0; 1]);
    }
}

/// The exchange up to its last frame, which it returns; `None` when the Client left.
fn exchange<S: io::Read + io::Write>(
    stream: &mut S,
    spake: &[u8],
    identity: &ServerIdentity,
    send: &mut impl FnMut(&mut S, Option<Refusal>, Option<PairingStep>) -> Result<(), ()>,
) -> Option<(Option<Refusal>, Option<PairingStep>)> {
    let refuse = |refusal| Some((Some(refusal), None));
    let code = match identity.code_status() {
        CodeStatus::Open(code) => code,
        CodeStatus::Retired => return refuse(Refusal::CodeRetired),
        CodeStatus::Gone => return refuse(Refusal::CodeGone),
    };
    let (responder, ours) = match Responder::start(&code, spake) {
        Ok(started) => started,
        Err(error) => return refuse(Refusal::Malformed(error.to_string())),
    };
    send(stream, None, Some(PairingStep::Spake(ours))).ok()?;
    let confirmation = match condr_core::protocol::read_message::<_, ClientHandshake>(stream) {
        Ok(ClientHandshake::Pairing(PairingStep::Confirm(confirmation))) => confirmation,
        Ok(_) => return refuse(Refusal::Malformed("expected a confirmation".into())),
        Err(error) => {
            tracing::debug!("pairing code exchange abandoned: {error}");
            return None;
        }
    };
    match identity.try_code(&code, responder.confirmed(&confirmation)) {
        CodeTry::Redeemed(invite) => {
            tracing::info!("pairing code redeemed; the Invite follows");
            let sealed = responder.seal(&identity.public_key(), &invite);
            Some((None, Some(PairingStep::Sealed(sealed))))
        }
        CodeTry::Wrong => {
            tracing::warn!("pairing code refused: wrong code");
            refuse(Refusal::CodeWrong)
        }
        CodeTry::Retired => refuse(Refusal::CodeRetired),
        CodeTry::Gone => refuse(Refusal::CodeGone),
    }
}
