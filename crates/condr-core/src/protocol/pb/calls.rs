//! The Call envelope on the wire (ADR 0104): a method's request and response travel as
//! the bytes of their own message, so the envelope never changes when a method is added.

use super::*;
use crate::protocol::calls::{EncodedPayload, Failure, Request, kind};
use crate::protocol::{Call, ClientMessage, Reply, ServerId, SessionId};

/// More details than any Failure carries.
const MAX_FAILURE_DETAILS: usize = 64;

pub(super) fn encode_call(call: &Call) -> Result<super::Call, String> {
    Ok(super::Call {
        id: call.id,
        server_id: call.server_id.0,
        session_id: call.session_id.0,
        method: call.request.method().to_owned(),
        payload: call.request.encode_payload()?,
    })
}

/// A method or request this build does not know is [`ClientMessage::UnknownCall`], which
/// the Server answers; only a malformed payload is an error.
pub(super) fn decode_call(call: super::Call) -> WireResult<ClientMessage> {
    Ok(match Request::decode(&call.method, &call.payload) {
        Ok(Some(request)) => ClientMessage::Call(Call {
            id: call.id,
            server_id: ServerId(call.server_id),
            session_id: SessionId(call.session_id),
            request,
        }),
        Ok(None) | Err(WireError::Unknown) => ClientMessage::UnknownCall { id: call.id },
        Err(error) => return Err(error),
    })
}

pub(super) fn encode_reply(reply: &Reply) -> super::Reply {
    super::Reply {
        id: reply.id,
        outcome: Some(match &reply.outcome {
            Ok(payload) => reply::Outcome::Payload(payload.0.clone()),
            Err(failure) => reply::Outcome::Failure(super::Failure {
                kind: failure.kind.clone(),
                message: failure.message.clone(),
                details: failure.details.clone().into_iter().collect(),
            }),
        }),
        more: reply.more,
    }
}

/// An outcome from a newer Server fails only its Call (ADR 0104).
pub(super) fn decode_reply(reply: super::Reply) -> WireResult<Reply> {
    Ok(Reply {
        id: reply.id,
        outcome: match reply.outcome {
            Some(reply::Outcome::Payload(payload)) => Ok(EncodedPayload(payload)),
            Some(reply::Outcome::Failure(failure)) => {
                bounded(
                    failure.details.len(),
                    MAX_FAILURE_DETAILS,
                    "failure details",
                )?;
                Err(Failure {
                    kind: failure.kind,
                    message: failure.message,
                    details: failure.details.into_iter().collect(),
                })
            }
            None => Err(Failure::new(
                kind::UNDECODABLE,
                "this build cannot read the Server's answer; update it",
            )),
        },
        more: reply.more,
    })
}
