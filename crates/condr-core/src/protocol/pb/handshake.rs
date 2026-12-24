use super::*;
use crate::protocol::{ClientHandshake, Hello, PairingStep, Refusal, ServerId, SessionId, Welcome};

/// More Call methods than any Server serves.
const MAX_METHODS: usize = 4096;

pub(super) fn key(bytes: Vec<u8>, field: &str) -> WireResult<[u8; 32]> {
    bytes
        .try_into()
        .map_err(|_| malformed(format!("{field} is not 32 bytes")))
}

fn encode_step(step: &PairingStep) -> super::PairingStep {
    use pairing_step::Step;
    let step = match step {
        PairingStep::Spake(bytes) => Step::Spake(bytes.clone()),
        PairingStep::Confirm(bytes) => Step::Confirm(bytes.clone()),
        PairingStep::Sealed(bytes) => Step::Sealed(bytes.clone()),
    };
    super::PairingStep { step: Some(step) }
}

fn decode_step(step: super::PairingStep) -> WireResult<PairingStep> {
    use pairing_step::Step;
    Ok(match member(step.step)? {
        Step::Spake(bytes) => PairingStep::Spake(bytes),
        Step::Confirm(bytes) => PairingStep::Confirm(bytes),
        Step::Sealed(bytes) => PairingStep::Sealed(bytes),
    })
}

fn encode_hello(hello: &Hello) -> super::Hello {
    super::Hello {
        protocol: hello.protocol,
        build: hello.build.clone(),
        client_name: hello.client_name.clone(),
        min_server_protocol: hello.min_server_protocol,
        push: hello.push,
        tasks: hello.tasks,
    }
}

fn decode_hello(hello: super::Hello) -> Hello {
    Hello {
        protocol: hello.protocol,
        build: hello.build,
        client_name: hello.client_name,
        min_server_protocol: hello.min_server_protocol,
        push: hello.push,
        tasks: hello.tasks,
    }
}

impl From<&ClientHandshake> for super::ClientHandshake {
    fn from(handshake: &ClientHandshake) -> Self {
        use client_handshake::Kind;
        let kind = match handshake {
            ClientHandshake::Hello(hello) => Kind::Hello(encode_hello(hello)),
            ClientHandshake::Streams(hello) => Kind::Streams(StreamsHello {
                hello: Some(encode_hello(hello)),
            }),
            ClientHandshake::Credential { invite } => Kind::Credential(Credential {
                invite: invite.to_vec(),
            }),
            ClientHandshake::Tunnel { device, invite } => Kind::Tunnel(Tunnel {
                device: device.to_vec(),
                invite: invite.map(|invite| invite.to_vec()),
                slot: None,
            }),
            ClientHandshake::TunnelSlot { slot } => Kind::Tunnel(Tunnel {
                device: Vec::new(),
                invite: None,
                slot: Some(slot.clone()),
            }),
            ClientHandshake::Pairing(step) => Kind::Pairing(encode_step(step)),
        };
        Self { kind: Some(kind) }
    }
}

impl TryFrom<super::ClientHandshake> for ClientHandshake {
    type Error = WireError;

    fn try_from(handshake: super::ClientHandshake) -> WireResult<Self> {
        use client_handshake::Kind;
        Ok(match member(handshake.kind)? {
            Kind::Hello(hello) => Self::Hello(decode_hello(hello)),
            Kind::Streams(streams) => {
                Self::Streams(decode_hello(required(streams.hello, "streams hello")?))
            }
            Kind::Credential(credential) => Self::Credential {
                invite: key(credential.invite, "invite")?,
            },
            Kind::Tunnel(Tunnel {
                slot: Some(slot), ..
            }) => Self::TunnelSlot { slot },
            Kind::Tunnel(tunnel) => Self::Tunnel {
                device: key(tunnel.device, "device")?,
                invite: tunnel
                    .invite
                    .map(|invite| key(invite, "invite"))
                    .transpose()?,
            },
            Kind::Pairing(step) => Self::Pairing(decode_step(step)?),
        })
    }
}

impl From<&Welcome> for super::Welcome {
    fn from(welcome: &Welcome) -> Self {
        Self {
            protocol: welcome.protocol,
            build: welcome.build.clone(),
            server_id: welcome.server_id.0,
            session_id: welcome.session_id.0,
            refusal: welcome.refusal.as_ref().map(super::Refusal::from),
            min_client_protocol: welcome.min_client_protocol,
            device_name: welcome.device_name.clone(),
            pairing: welcome.pairing.as_ref().map(encode_step),
            methods: welcome.methods.clone(),
        }
    }
}

impl TryFrom<super::Welcome> for Welcome {
    type Error = WireError;

    fn try_from(welcome: super::Welcome) -> WireResult<Self> {
        bounded(welcome.methods.len(), MAX_METHODS, "methods")?;
        Ok(Self {
            protocol: welcome.protocol,
            build: welcome.build,
            server_id: ServerId(welcome.server_id),
            session_id: SessionId(welcome.session_id),
            refusal: welcome.refusal.map(Refusal::from),
            min_client_protocol: welcome.min_client_protocol,
            device_name: welcome.device_name,
            pairing: welcome.pairing.map(decode_step).transpose()?,
            methods: welcome.methods,
        })
    }
}

impl From<&Refusal> for super::Refusal {
    fn from(refusal: &Refusal) -> Self {
        use refusal::Reason;
        let reason = match refusal {
            Refusal::IncompatibleProtocol => Reason::IncompatibleProtocol(Empty {}),
            Refusal::NotAuthorized(reason) => Reason::NotAuthorized(reason.clone()),
            Refusal::PairingFailed(reason) => Reason::PairingFailed(reason.clone()),
            Refusal::DeviceRevoked => Reason::DeviceRevoked(Empty {}),
            Refusal::Malformed(reason) => Reason::Malformed(reason.clone()),
            Refusal::TunnelFailed(reason) => Reason::TunnelFailed(reason.clone()),
            Refusal::CodeUnknown => Reason::CodeUnknown(Empty {}),
            Refusal::CodeWrong => Reason::CodeWrong(Empty {}),
            Refusal::CodeRetired => Reason::CodeRetired(Empty {}),
            Refusal::CodeGone => Reason::CodeGone(Empty {}),
            // Never sent: a Server only refuses for reasons it knows.
            Refusal::Unknown => return Self { reason: None },
        };
        Self {
            reason: Some(reason),
        }
    }
}

impl From<super::Refusal> for Refusal {
    fn from(refusal: super::Refusal) -> Self {
        use refusal::Reason;
        match refusal.reason {
            Some(Reason::IncompatibleProtocol(_)) => Self::IncompatibleProtocol,
            Some(Reason::NotAuthorized(reason)) => Self::NotAuthorized(reason),
            Some(Reason::PairingFailed(reason)) => Self::PairingFailed(reason),
            Some(Reason::DeviceRevoked(_)) => Self::DeviceRevoked,
            Some(Reason::Malformed(reason)) => Self::Malformed(reason),
            Some(Reason::TunnelFailed(reason)) => Self::TunnelFailed(reason),
            Some(Reason::CodeUnknown(_)) => Self::CodeUnknown,
            Some(Reason::CodeWrong(_)) => Self::CodeWrong,
            Some(Reason::CodeRetired(_)) => Self::CodeRetired,
            Some(Reason::CodeGone(_)) => Self::CodeGone,
            None => Self::Unknown,
        }
    }
}
