//! What Condr reads of `codex app-server`'s types, and no more (ADR 0115). Each field is read
//! on its own: one that is missing, `null` or of another shape than expected is its default,
//! so a newer Codex costs at most what it changed. The tests check them against the schema the
//! installed `codex` generates.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::collections::BTreeMap;

fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    deserializer: D,
) -> Result<T, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

macro_rules! wire {
    ($($(#[$doc:meta])* $name:ident { $($(#[$attribute:meta])* $field:ident: $type:ty,)* })*) => {$(
        $(#[$doc])*
        #[derive(Clone, Debug, Default, Deserialize)]
        #[cfg_attr(test, derive(serde::Serialize))]
        #[serde(rename_all = "camelCase")]
        pub(super) struct $name {
            $($(#[$attribute])* #[serde(default, deserialize_with = "lenient")] pub $field: $type,)*
        }
    )*};
}

/// Reads one of the types below, which nothing but a value that is no object makes empty.
pub(super) fn read<T: DeserializeOwned + Default>(value: Value) -> T {
    serde_json::from_value(value).unwrap_or_default()
}

wire! {
    Initialized { user_agent: String, }
    Account { account: Option<Value>, requires_openai_auth: bool, }
    Config { projects: BTreeMap<String, Project>, }
    ConfigRead { config: Config, }
    /// Its fields alone are not in camel case.
    Project { #[serde(rename = "trust_level")] trust_level: Option<String>, }

    Page { data: Vec<Value>, next_cursor: Option<String>, }
    Thread {
        id: String,
        name: Option<String>,
        preview: String,
        cwd: String,
        ephemeral: bool,
        parent_thread_id: Option<String>,
        updated_at: u64,
        git_info: Option<GitInfo>,
    }
    GitInfo { branch: Option<String>, }
    /// What `thread/start` and `thread/resume` answer.
    Opened {
        thread: Thread,
        model: Option<String>,
        reasoning_effort: Option<String>,
        approval_policy: Value,
        approvals_reviewer: Option<String>,
        sandbox: Value,
        active_permission_profile: Option<Profile>,
        collaboration_mode: Option<CollaborationMode>,
    }
    Profile { id: String, }
    ThreadSettings {
        model: Option<String>,
        effort: Option<String>,
        approval_policy: Value,
        approvals_reviewer: Option<String>,
        sandbox_policy: Value,
        active_permission_profile: Option<Profile>,
        collaboration_mode: Option<CollaborationMode>,
    }
    CollaborationMode { mode: String, }

    Model {
        model: String,
        display_name: String,
        description: Option<String>,
        hidden: bool,
        supported_reasoning_efforts: Vec<Effort>,
        default_reasoning_effort: Option<String>,
        input_modalities: Option<Vec<String>>,
    }
    Effort { reasoning_effort: String, description: Option<String>, }
    SkillFolder { skills: Vec<Skill>, }
    Skill {
        name: String,
        description: Option<String>,
        path: String,
        enabled: bool,
        interface: Option<SkillInterface>,
    }
    SkillInterface { short_description: Option<String>, }

    Turn {
        id: String,
        root_turn_id: Option<String>,
        status: String,
        error: Option<TurnError>,
        started_at: Option<u64>,
        completed_at: Option<u64>,
        items: Vec<Value>,
    }
    TurnError { message: String, }
    /// The answer to `turn/start` and `review/start`; `thread/compact/start` has no Turn in its.
    Began { turn: Option<Turn>, }
    HistoryItem { turn_id: String, item: Value, }

    /// The parameters of every notification Condr reads, each of which has some of them.
    Notice {
        thread_id: Option<String>,
        turn_id: String,
        turn: Turn,
        status: Status,
        item: Value,
        item_id: String,
        started_at_ms: Option<u64>,
        completed_at_ms: Option<u64>,
        delta: String,
        summary_index: u64,
        thread_settings: Option<ThreadSettings>,
        token_usage: TokenUsage,
        thread_name: Option<String>,
        goal: Goal,
        plan: Vec<Step>,
        error: TurnError,
        will_retry: bool,
        request_id: Value,
        message: String,
        summary: String,
        details: Option<String>,
        to_model: String,
    }
    Status { #[serde(rename = "type")] kind: String, }
    TokenUsage { last: Tokens, model_context_window: Option<u64>, }
    Tokens { total_tokens: u64, }
    Goal { status: String, }
    Step { step: String, status: String, }

    /// The parameters of every request Codex makes that Condr carries.
    Ask {
        thread_id: Option<String>,
        turn_id: Option<String>,
        item_id: Option<String>,
        reason: Option<String>,
        command: Option<String>,
        available_decisions: Option<Vec<Value>>,
        proposed_execpolicy_amendment: Option<Vec<String>>,
        network_approval_context: Option<Network>,
        additional_permissions: Option<Value>,
        grant_root: Option<String>,
        permissions: Value,
        questions: Vec<AskedQuestion>,
        server_name: String,
        mode: String,
        message: String,
        url: String,
        requested_schema: Form,
        #[serde(rename = "_meta")] meta: AskMeta,
    }
    Network { host: String, protocol: String, }
    AskedQuestion {
        id: String,
        header: Option<String>,
        question: String,
        is_other: bool,
        is_secret: bool,
        options: Option<Vec<AskedOption>>,
    }
    AskedOption { label: String, description: Option<String>, }
    /// What Codex says beside an MCP server's words: with `approval_kind` it asks for itself
    /// whether the tool may run.
    AskMeta {
        #[serde(rename = "codex_approval_kind")] approval_kind: Option<String>,
        persist: Value,
        #[serde(rename = "tool_title")] tool_title: Option<String>,
        #[serde(rename = "tool_description")] tool_description: Option<String>,
        #[serde(rename = "tool_params")] tool_params: Option<Value>,
    }
    Form { properties: serde_json::Map<String, Value>, required: Vec<String>, }
    Field {
        #[serde(rename = "type")] kind: String,
        title: Option<String>,
        description: Option<String>,
        #[serde(rename = "enum")] values: Option<Vec<String>>,
        enum_names: Option<Vec<String>>,
        one_of: Option<Vec<Choice>>,
        any_of: Option<Vec<Choice>>,
        items: Option<Box<Field>>,
    }
    Choice { #[serde(rename = "const")] value: String, title: Option<String>, }

    UserItem { client_id: Option<String>, content: Vec<Input>, }
    Input {
        #[serde(rename = "type")] kind: String,
        text: String,
        url: Option<String>,
        path: Option<String>,
    }
    AnswerItem { text: String, questions: Option<Vec<AsyncQuestion>>, }
    AsyncQuestion { title: String, options: Vec<String>, }
    ReasoningItem { summary: Vec<String>, content: Vec<String>, }
    CommandItem {
        command: String,
        status: String,
        command_actions: Vec<Action>,
        aggregated_output: Option<String>,
        exit_code: Option<i32>,
    }
    Action {
        #[serde(rename = "type")] kind: String,
        name: Option<String>,
        path: Option<String>,
        query: Option<String>,
    }
    FilesItem { changes: Vec<Change>, status: String, }
    Change { path: String, kind: ChangeKind, diff: String, }
    ChangeKind {
        #[serde(rename = "type")] kind: String,
        #[serde(rename = "move_path")] move_path: Option<String>,
    }
    McpItem {
        server: String,
        tool: String,
        arguments: Value,
        status: String,
        result: Option<McpResult>,
        error: Option<TurnError>,
    }
    McpResult { content: Vec<Block>, structured_content: Option<Value>, }
    /// A piece of a tool's result, as MCP has it or as Codex's own tools do.
    Block {
        #[serde(rename = "type")] kind: String,
        text: Option<String>,
        data: Option<String>,
        mime_type: Option<String>,
        image_url: Option<String>,
    }
    DynamicItem {
        namespace: Option<String>,
        tool: String,
        arguments: Value,
        content_items: Option<Vec<Block>>,
        status: String,
        success: Option<bool>,
    }
    AgentItem {
        tool: String,
        status: String,
        prompt: Option<String>,
        receiver_thread_ids: Vec<String>,
    }
    ActivityItem { kind: String, agent_thread_id: String, agent_path: String, }
    SearchItem { query: String, action: Option<SearchAction>, }
    SearchAction { url: Option<String>, pattern: Option<String>, }
    ViewItem { path: String, }
    ImageItem {
        status: String,
        revised_prompt: Option<String>,
        result: Option<String>,
        saved_path: Option<String>,
    }
    SleepItem { duration_ms: u64, }
    HookItem { fragments: Vec<Fragment>, }
    Fragment { text: String, }
    OutputItem { name: String, output: Value, }
    ReviewItem { review: String, }
    PlanItem { text: String, }
}

/// One item of a thread.
#[derive(Clone, Debug)]
pub(super) struct Item {
    pub id: String,
    pub started: Option<u64>,
    pub completed: Option<u64>,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub(super) enum Kind {
    User(UserItem),
    Answer(AnswerItem),
    Plan(PlanItem),
    Reasoning(ReasoningItem),
    Command(CommandItem),
    Files(FilesItem),
    Mcp(McpItem),
    Dynamic(DynamicItem),
    Agent(AgentItem),
    Activity(ActivityItem),
    Search(SearchItem),
    View(ViewItem),
    Image(ImageItem),
    Sleep(SleepItem),
    Hook(HookItem),
    Output(OutputItem),
    ReviewBegan(ReviewItem),
    ReviewEnded,
    Compaction,
    /// By the name Codex gives it.
    Unknown(String),
}

impl Item {
    pub(super) fn read(value: Value) -> Self {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        let id = match text("id") {
            id if id.is_empty() => uuid::Uuid::now_v7().to_string(),
            id => id,
        };
        let (started, completed) = (
            value["startedAtMs"].as_u64(),
            value["completedAtMs"].as_u64(),
        );
        let kind = match text("type").as_str() {
            "userMessage" => Kind::User(read(value)),
            "agentMessage" => Kind::Answer(read(value)),
            "plan" => Kind::Plan(read(value)),
            "reasoning" => Kind::Reasoning(read(value)),
            "commandExecution" => Kind::Command(read(value)),
            "fileChange" => Kind::Files(read(value)),
            "mcpToolCall" => Kind::Mcp(read(value)),
            "dynamicToolCall" => Kind::Dynamic(read(value)),
            "collabAgentToolCall" => Kind::Agent(read(value)),
            "subAgentActivity" => Kind::Activity(read(value)),
            "webSearch" => Kind::Search(read(value)),
            "imageView" => Kind::View(read(value)),
            "imageGeneration" => Kind::Image(read(value)),
            "sleep" => Kind::Sleep(read(value)),
            "hookPrompt" => Kind::Hook(read(value)),
            "functionCallOutput" => Kind::Output(read(value)),
            "enteredReviewMode" => Kind::ReviewBegan(read(value)),
            "exitedReviewMode" => Kind::ReviewEnded,
            "contextCompaction" => Kind::Compaction,
            other => Kind::Unknown(other.to_owned()),
        };
        Self {
            id,
            started,
            completed,
            kind,
        }
    }
}
