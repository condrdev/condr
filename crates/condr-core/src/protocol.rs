//! Versioned, transport-independent server/client protocol.
//!
//! The server owns the runtime. A frozen [`ClientHandshake`] receives only a frozen
//! [`Welcome`] (see `handshake`). Clients explicitly request a lightweight overview
//! or a complete Bootstrap, then optionally subscribe to ordered reliable events
//! and coalesced terminal visual frames. The same framing works over local IPC
//! and authenticated, encrypted TCP transports.

mod bootstrap;
mod calls;
mod framing;
mod handshake;
mod messages;
pub(crate) mod pb;
mod stream;
mod workspace_request;

use crate::{
    AgentSnapshot, PaneDirection, PaneId, SessionSnapshot, SplitDirection, TabId, TerminalColors,
    TerminalCommand, TerminalProgress, TerminalView, TerminalViewFrame, Viewer, WorkspaceId,
    WorktreeFolder, WorktreeSetup,
};
use std::collections::HashSet;
use std::fmt;
use std::io::{self, Read, Write};
use std::path::PathBuf;

pub use relative_path::{RelativePath, RelativePathBuf};

pub use bootstrap::BootstrapAssembler;
pub use calls::{
    AdminCall, AdminRequest, AdminResponse, AgentCall, AgentHooks, AgentInfos, AgentInstallations,
    AgentPrompt, AgentRequest, AgentResponse, AgentSkill, AgentStart, AgentUnread, AgentWait,
    Answer, BranchNames, BrowseDirectory, Call, Caller, ChatActor, ChatAnswer, ChatCall,
    ChatChange, ChatDraft, ChatFile, ChatFileQuery, ChatFiles, ChatFork, ChatMessageRef,
    ChatOfferQuery, ChatOpen, ChatOpened, ChatPage, ChatPageRequest, ChatPlace, ChatRead,
    ChatRequest, ChatRequestPart, ChatRequestPartQuery, ChatRequestQuery, ChatRequests,
    ChatResponse, ChatSend, ChatSent, ChatStepRef, ChatTurns, ChatWait, ChatWaited, ChatWatch,
    ConversationOpen, ConversationQuery, Conversations, CopySelection, DeviceRevoked, DiskStatus,
    EncodedPayload, Failure, FileMutationDone, FileMutationRequest, FilesCall, FilesRequest,
    FilesResponse, GitBranchesRequest, GitCall, GitCommitBranchesRequest, GitCommitRequest,
    GitDiffRequest, GitLogRequest, GitOldFileRequest, GitRequest, GitResponse, GpuStatus,
    GroupCall, GroupMemberAdd, GroupMemberRemove, GroupMessageRef, GroupPage, GroupPageRequest,
    GroupRequest, GroupResponse, GroupSend, GroupSent, GroupStart, GroupStarted, GroupStatus,
    GroupTarget, Handover, HandoverProgress, InboundCall, LayoutApplied, LayoutCall, LayoutRequest,
    LayoutResponse, METHODS, MachineStatus, PaneCall, PaneRequest, PaneResponse, PaneText,
    PastConversation, PathRequest, PeerPath, PeerPathRequest, PeerRoute, ReadPane,
    RefreshWorkspace, Reply, ReplySink, RepositoryCall, RepositoryRequest, RepositoryResponse,
    Request, Respond, Responder, Response, RevokeDevice, SaveListen, SaveP2p,
    SaveRepositorySettings, SaveRunConfigurations, SendInput, ServerClients, ServerInvite,
    ServerStatus, SetServerSettings, TaskArchive, TaskCall, TaskCreate, TaskEdit, TaskList,
    TaskReorder, TaskRequest, TaskResponse, TaskStart, TaskStarted, TaskUpdate, Tasks, TeamCall,
    TeamName, TeamRequest, TeamResponse, Teams, TerminalCopied, UsedOf, Watch, WorkspaceQuery,
    WorktreeCall, WorktreeRequest, WorktreeResponse, WorktreeSetupStatus, Written, compat, kind,
};
pub use framing::{
    FramingError, MAX_FRAME_PREFIX, WireMessage, WirePaneFrame, decode_bootstrap_record,
    decode_pane_terminal_frame, encode_bootstrap_record, encode_frame, encode_pane_terminal_frame,
    frame_terminal_batch, read_message, read_message_with_limit, terminal_batch_overhead,
    write_client_message, write_message, write_message_with_limit,
};
pub use handshake::{ClientHandshake, Hello, PairingStep, Refusal, Welcome};
pub use messages::{
    AgentChat, AgentInfo, AgentReply, BootstrapBatch, BootstrapHeader, BootstrapRecord,
    ClientMessage, ClipboardImageFormat, DEFAULT_CHAT_IDLE_MINUTES, DiffBase, GitBaseChanges,
    GitHead, LayoutCommand, LayoutResult, PaneAgentSnapshot, PaneTerminalFrame,
    PaneTerminalMetadata, PaneTerminalSnapshot, RelativeAge, RepositoryGitSnapshot, RuntimeEpoch,
    ServerAdminCommand, ServerAdminResponse, ServerClientInfo, ServerId, ServerLogRecord,
    ServerMessage, ServerSetting, ServerSettings, SessionBootstrap, SessionEvent, SessionId,
    SessionOverview, TaskReply, TeamReply, TerminalFrameBatch, TerminalFrameChunk, UnknownMessage,
    Uptime, WorkspaceGitSnapshot, relative_age, uptime_text,
};
pub use messages::{
    LayoutRejection, RemovalPreview, RepositorySettings, RunConfiguration, RunEntry,
    WorktreeTeardown,
};
pub use pb::{
    decode_chat_message, decode_chat_request, decode_chat_sender, decode_group_entry,
    decode_group_record, decode_team_record, encode_chat_message, encode_chat_request,
    encode_chat_sender, encode_group_entry, encode_group_record, encode_team_record,
};
pub use stream::{
    MAX_STREAM_CHUNK, MAX_STREAM_FRAME_SIZE, MAX_STREAMS, STREAM_WINDOW, StreamClientMessage,
    StreamError, StreamFile, StreamMessage, StreamServerMessage, StreamTarget,
};
pub use workspace_request::WorkspaceRequest;

/// This build's protocol (ADR 0028). Fields and oneof members are added without raising
/// it past what the minimums below accept; only a change an older peer cannot survive
/// raises a minimum.
pub const PROTOCOL_VERSION: u32 = 1;
/// The oldest Client protocol this Server works with.
pub const MIN_CLIENT_PROTOCOL: u32 = 1;
/// The oldest Server protocol this Client works with.
pub const MIN_SERVER_PROTOCOL: u32 = 1;
/// The [`ServerMessage::Error`] a Server answers [`ClientMessage::Unknown`] with. Released
/// Servers send exactly this, and a Client tells a refusal by it (ADR 0050), so it is frozen.
pub const UNSUPPORTED_REQUEST: &str = "this Server does not support that request; update it";
/// The longest a Call that waits for an Agent, or for a message's Turn, may ask to.
pub const MAX_AGENT_WAIT_MS: u64 = 300_000;
pub const MAX_FRAME_SIZE: usize = 2 * 1024 * 1024;
/// The largest image the Preview Pane shows (ADR 0037): its bytes ride one reply frame,
/// with room left for the reply's own fields.
// ponytail: one frame per image; chunk the reply if larger screenshots need showing.
pub const MAX_IMAGE_BYTES: u64 = (MAX_FRAME_SIZE - 64 * 1024) as u64;
/// How long a subscribed Client's writer may stay silent before it sends a `Ping`, so the
/// Server can tell a window that went away from one that is only idle (ADR 0036).
pub const HEARTBEAT_INTERVAL: std::time::Duration = std::time::Duration::from_secs(10);
/// The largest clipboard image a Client may paste into a remote Pane (ADR 0012).
pub const MAX_CLIPBOARD_IMAGE_BYTES: usize = 16 * 1024 * 1024;
/// The inbound frame allowance for `ClientMessage::PasteImage` alone: the image plus the
/// message's own fields. Every other message keeps `MAX_FRAME_SIZE`.
pub const MAX_IMAGE_FRAME_SIZE: usize = MAX_CLIPBOARD_IMAGE_BYTES + 1024;
pub const MAX_BOOTSTRAP_BATCHES: u32 = 65_536;
/// The largest chunked record: a full-grid Terminal record is at most 16 MiB of cell
/// text, 4 MiB of hyperlink table and about 1 MiB of columns, and
/// `the_largest_terminal_record_fits_the_record_limit` holds it to that (ADR 0028).
pub const MAX_CHUNKED_RECORD_SIZE: usize = 24 * 1024 * 1024;
pub const MAX_BOOTSTRAP_TOTAL_SIZE: usize = 64 * 1024 * 1024;
pub const MAX_CHUNK_PAYLOAD_SIZE: usize = MAX_FRAME_SIZE - 256;
/// Bytes a framed `BootstrapBatch` adds on top of its payload: the varint length prefix
/// plus the protobuf envelope (tags, identifiers, indices, payload length).
pub const BOOTSTRAP_BATCH_FRAME_OVERHEAD: usize = 64;
/// The largest complete framed Bootstrap the limits above allow: one header frame, every
/// batch envelope, and the aggregate record payload.
pub const MAX_FRAMED_BOOTSTRAP_BYTES: usize = (MAX_FRAME_SIZE + MAX_FRAME_PREFIX)
    + MAX_BOOTSTRAP_TOTAL_SIZE
    + MAX_BOOTSTRAP_BATCHES as usize * BOOTSTRAP_BATCH_FRAME_OVERHEAD;
