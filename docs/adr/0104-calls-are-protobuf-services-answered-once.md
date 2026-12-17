# Calls Are Protobuf Services Answered Once

Status: accepted 2026-12-17. Amends ADR 0028, whose request and reply members each carried their own address, request id and error.

Each request a Client made was its own `ClientMessage` member, repeating the Server, the Session and a request id in its own way, and each answer its own `ServerMessage` member. A request failed in one of eight shapes: an `err` string in its reply, `FileMutationResult::Failed`, `LayoutRejected`, a Task's, Team's or Agent's error code, a refusal reply, or a bare `Error` that named no request. Adding a request touched about twelve places in ten files, a new way of failing was often a protocol change, and every feature paired answers with its requests by hand, down to guessing from an error's text which request a Server that did not know one had refused.

## Prior art

Read from each project's source on 2026-12-17.

- **herdr** (core, the TUI's socket API, and herdr-app, its GPUI client; Apache-2.0) speaks JSON-RPC 2.0. One `methods!` table names every method, a failure is `{code, kind, message, hint}`, `hello` answers with the methods the server has, and a test holds the released schema stable. herdr-app sends JSON-RPC on one channel of its framed connection and keeps a map of the requests awaiting replies.
- **Zed** (GPL, read for ideas only) wraps every protobuf message in an `Envelope{id, responding_to}`, declares which messages answer which with a `request_messages!` table, and fails with `Error{code, tags}`.
- **WezTerm** (MIT) numbers each PDU in a `pdu!` table and carries a serial in the frame header that the response repeats, failing with `ErrorResponse`.
- **ttrpc** (Apache-2.0) is gRPC's service and method naming over its own small frame, answered with gRPC's `Status`; gRPC's `ErrorInfo` (AIP-193) adds a machine-readable `reason` and `metadata` to it.

All four answer a request once, by its id, from one table of methods, with one failure shape.

## Decision

**The control plane is Calls.** Every request a Client waits on an answer for is a method of a protobuf `service` in `proto/condr/v1/`, one service per domain (`GitService`, …), and the services are the one table of what a Client may ask. A Call is `ClientMessage.call`, `Call{id, server_id, session_id, method, payload}`: the method is named `/condr.v1.<Service>/<Method>`, as gRPC and ttrpc name it, and the payload is the bytes of the method's request message. Its answer is `ServerMessage.reply`, `Reply{id, oneof {payload, failure}}`. Adding a method never changes the envelope.

**Each Call is answered exactly once.** A Call with an id gets one Reply: its method's response, an empty payload for a method that returns `Empty`, or a Failure. Id 0 asks for no answer: success is silence and a failure comes back with id 0, which the GUI shows as an error toast and nothing else. The Server's code for a method receives the request and a typed `Respond<T>`, whose `ok`, `fail` or `answer` sends the Reply. One dropped unanswered, by a panic or by a path that forgot, answers with `internal_error` in `answer_or_fail`'s words, never with silence a Client would wait on (ADR 0053); so does an answer too large for a frame, which would otherwise close the connection. A Reply takes the connection's one reliable queue, so the `LayoutChanged` event a Layout Call publishes still reaches the asker before its answer (ADR 0010).

**A Failure is `{kind, message, details}`.** `kind` is a stable snake_case name for code to branch on, from one catalogue, `condr_core::protocol::kind`; `message` is for people and is relayed as it came (ADR 0066); `details` holds what a kind adds, such as a Task Start's `step`. Kinds are an open set: a Client meeting one it does not know shows the message, so a new way of failing is not a protocol change. The kinds the CLI documents keep their names.

**The Server and Session are the Call's**, checked once before the method's code runs: a Call naming another is answered with `stale_session`. The Workspace or Pane a request is about stays in its request message.

**The code around the methods is generated from the services.** `condr-core`'s `build.rs` reads them from the descriptors `protox` already builds and writes the method list, a request and a response enum per service and for all of them, the Server's `<Service>Call` enum that pairs each request with its `Respond<T>`, and the Client's `Answer` enum, one variant per method holding the id, the request and `Result<response, Failure>`. Each request and response message has a domain type of the same name, or an alias where the domain already has one (`BranchNames` is `Vec<String>`), and its conversion stays hand-written in `pb/` beside the others (ADR 0028). Each domain's Server module matches its service's `Call` enum exhaustively. No RPC library: ttrpc and tonic each own the connection, which here is ADR 0004's writer and its droppable visual slot, ADR 0028's handshake and the transports of ADR 0011, 0015 and 0025.

**The Client keeps its Calls in flight.** `condr-client`'s connection records each Call it sends with an id and reads each Reply's payload as the response of the request it answers, so the GUI receives an `Answer` that hands its own request back and routes it by variant. A payload this build cannot read fails only that Call, with `undecodable`; a closed connection drops what was in flight. The CLI's `call()` waits on one Call at a time, as its requests always did.

**`Welcome` lists the methods the Server answers.** A Server answers a method it does not know with `unsupported`; a Client hides what a Server's list lacks (ADR 0028) and answers a Call of such a method with `unsupported` itself, never sending it.

**What stays outside Calls.** The Session stream (the snapshot, the overview, the subscription and its events), terminal frames and the visual slot (ADR 0004), `Ping`, Stream connections (ADR 0061), terminal input and pasted images (the hottest path, and the frame size check reads the image's member), connection state that has no answer (`WatchTerminals`, `WatchTeamLog`, `TerminalColors`, `Detach`), and what the Server sends unasked (`Notice`, `WorktreeReady`, `ServerStopping`). There are no streaming Calls: no Call needs one yet.

**A 0.3.3 peer keeps working, compat(0.3.3).** The Server answers each message in the form it arrived in: a flat member with its own reply, served by the same code as the Call it stands for; the Agent requests a Client asks side by side, an agent's hooks and the Agents on PATH, are answered on the connection's loop in the order they came, by which a 0.3.3 Client pairs its id-less `AgentResult`s. A Client tells a 0.3.3 Server by a `Welcome` without methods, sends each Call as its flat member, and turns that member's reply into the Call's answer; an error such a reply carries only as text has the kind `rejected`. A reply that carries no id, as `ServerAdmin`'s and `AgentResult`'s, answers the oldest Call of its method in flight, an `AgentResult` error, which names no method, the oldest Agent Call, `PaneText` the oldest read of its Pane, and a bare `Error`, how that Server refuses an admin command or a Pane's read, the oldest such Call in flight; on a stream that has had only its `Welcome`, as the CLI's Server commands open, the one Call in flight also takes a bare `Error` as its failure and, for a stop or a restart, `ServerStopping` as its answer. A 0.3.0 Server's bare "does not support" error answers the oldest Call in flight that it may lack, compat(0.3.0), as does the one a 0.3.3 Server sends for a Task's when built without Tasks, and for a Team's when built without Teams or named as another Server. Both live only in `protocol::compat` and the Client's Calls in flight; the domain code and the GUI see only Calls. The flat request and reply members go when 0.3.3 no longer updates in place.

## Considered

- **JSON-RPC 2.0, as herdr speaks it.** A second encoding beside protobuf, without the field numbers ADR 0028 chose for version skew, and the Companion's Swift and Kotlin would read it from no `.proto`.
- **A table in a Rust macro**, as Zed and WezTerm keep theirs. The `.proto` services say the same where every Client's language reads them, and `buf` lints and checks them.
- **ttrpc or tonic.** Each owns the connection, and ttrpc's prost is older than the workspace's.
- **Failure kinds declared per method.** No caller needs them yet.
- **Lists of features in `Hello` and `Welcome`.** The methods already say what a Server serves, and no Client hint needs more than the two it has.
- **Streaming Calls for the Team log.** One stream per Team run cannot keep the watch per Workspace that the log has; one comes with the first Call that needs it.
- **Telling a 0.3.3 Client by its `Hello`.** A new CLI's `Hello` is byte for byte a 0.3.3 one.
- **Terminal input as a Call.** It is the hottest message and answered by nothing.

## Tests

A Call and its Reply round-trip and answer the request they carry, a Failure keeps its kind and details, a Call dropped unanswered is answered with `internal_error` and an id-0 Call only on failure. A method or an outcome from a newer peer fails only its Call. `Welcome` names the generated method list. A 0.3.3 Client's flat request is served as a Call and answered in its own form, and a Call to a 0.3.3 Server goes as its flat member and its reply answers it, both from hand-built messages; the Server's existing tests of the flat members pass unchanged through that path. Over a real connection the Server answers a Call with its response, an unknown Workspace with `workspace_not_found`, another Session with `stale_session` and a newer Client's method with `unsupported`. The Client's Calls in flight answer each once, a method the `Welcome` did not name with `unsupported` unsent, a 0.3.3 Server's bare error answers the oldest admin Call, and a 0.3.0 Server's bare refusal answers the oldest Call it may lack.
