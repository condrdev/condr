//! Claude Code's tools: what a call does and shows, what its result adds, and what it asks
//! before it runs (ADR 0115). A tool not named here is shown by its name and arguments.

use super::content::{answered, blocks_text, either, image, inside, request_entry, text};
use condr_core::chat::{
    Entry, EntryContent, EntryStatus, Question, QuestionFormat, QuestionOption, RequestContent,
    RequestKind, RequestOutcome, RequestState, ToolCall, ToolCategory, ToolDiff, diff_stat,
    summary_line,
};
use condr_core::{DiffHunk, DiffLine, DiffLineKind, GitChangeStatus, text_hunks};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub(super) fn category(tool: &str) -> ToolCategory {
    match tool {
        "Read" | "NotebookRead" => ToolCategory::Read,
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => ToolCategory::Edit,
        "Bash" | "PowerShell" => ToolCategory::Run,
        "Glob" | "Grep" | "LS" => ToolCategory::Search,
        "WebFetch" | "WebSearch" | "web_search" | "web_fetch" => ToolCategory::Fetch,
        "Agent" | "Task" => ToolCategory::Subagent,
        _ => ToolCategory::Other,
    }
}

/// A call of `tool` before its result.
pub(super) fn call(tool: &str, input: &Value, directories: &[PathBuf]) -> ToolCall {
    let category = category(tool);
    let diffs = proposed(tool, input, directories);
    ToolCall {
        category,
        name: tool.to_owned(),
        title: title(tool, input, directories),
        input: arguments(category, input, &diffs),
        output: String::new(),
        diffs,
        images: Vec::new(),
        exit_code: None,
    }
}

fn title(tool: &str, input: &Value, directories: &[PathBuf]) -> String {
    let first = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| input[*key].as_str().filter(|text| !text.is_empty()))
            .map(summary_line)
    };
    let title = match category(tool) {
        ToolCategory::Read | ToolCategory::Edit => {
            file(input).map(|path| shown_path(path, directories))
        }
        ToolCategory::Search => first(&["pattern", "path"]),
        ToolCategory::Fetch => first(&["url", "query"]),
        ToolCategory::Run => first(&["description", "command"]),
        ToolCategory::Subagent => first(&["description", "prompt"]),
        ToolCategory::Other => first(&["description", "skill", "subject"]),
    };
    // `mcp__<server>__<tool>`.
    title.unwrap_or_else(|| match tool.strip_prefix("mcp__") {
        Some(name) => name.replacen("__", ": ", 1),
        None => tool.to_owned(),
    })
}

/// The whole command, or the arguments, without the one text that `diffs` shows whole.
fn arguments(category: ToolCategory, input: &Value, diffs: &[ToolDiff]) -> String {
    if category == ToolCategory::Run
        && let Some(command) = input["command"].as_str()
    {
        return command.to_owned();
    }
    let mut input = input.clone();
    // The CLI's record has them in another order than its request.
    input.sort_all_objects();
    if let Some(fields) = input.as_object_mut() {
        if diffs.iter().any(|diff| !diff.hunks.is_empty()) {
            fields.retain(|key, _| {
                !matches!(
                    key.as_str(),
                    "content" | "old_string" | "new_string" | "new_source"
                )
            });
        }
        if fields.is_empty() {
            return String::new();
        }
    }
    serde_json::to_string_pretty(&input).unwrap_or_default()
}

fn file(input: &Value) -> Option<&str> {
    input["file_path"]
        .as_str()
        .or(input["notebook_path"].as_str())
}

/// `path` relative to the Chat's directory where it is inside it, else as it came.
pub(super) fn shown_path(path: &str, directories: &[PathBuf]) -> String {
    let inside = directories
        .iter()
        .find_map(|directory| Path::new(path).strip_prefix(directory).ok())
        .filter(|inside| !inside.as_os_str().is_empty());
    match inside {
        Some(inside) => {
            let parts: Vec<_> = inside
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect();
            parts.join("/")
        }
        None => path.to_owned(),
    }
}

/// The change an edit is to make, from its arguments alone.
fn proposed(tool: &str, input: &Value, directories: &[PathBuf]) -> Vec<ToolDiff> {
    let Some(path) = file(input).filter(|_| category(tool) == ToolCategory::Edit) else {
        return Vec::new();
    };
    let edit = |edit: &Value| text_hunks(text(edit, "old_string"), text(edit, "new_string"));
    let (status, hunks) = match tool {
        "Write" => (
            GitChangeStatus::Added,
            text_hunks("", text(input, "content")),
        ),
        "NotebookEdit" => (
            GitChangeStatus::Modified,
            text_hunks("", text(input, "new_source")),
        ),
        "MultiEdit" => {
            let edits = input["edits"].as_array().into_iter().flatten();
            (GitChangeStatus::Modified, edits.flat_map(edit).collect())
        }
        _ => (GitChangeStatus::Modified, edit(input)),
    };
    if hunks.is_empty() {
        return Vec::new();
    }
    vec![diff(path, status, hunks, directories)]
}

fn diff(
    path: &str,
    status: GitChangeStatus,
    hunks: Vec<DiffHunk>,
    directories: &[PathBuf],
) -> ToolDiff {
    ToolDiff {
        path: shown_path(path, directories),
        old_path: None,
        status,
        stat: diff_stat(&hunks),
        hunks,
    }
}

/// What a tool answered: the block the model reads, and the fields beside it.
pub(super) struct ToolResult<'a> {
    id: &'a str,
    block: &'a Value,
    value: &'a Value,
    frame: &'a Value,
    /// A live frame's own notes on this call.
    meta: Option<&'a Value>,
}

impl<'a> ToolResult<'a> {
    pub(super) fn new(id: &'a str, block: &'a Value, frame: &'a Value) -> Self {
        let meta = frame["tool_result_meta"].as_array().into_iter().flatten();
        Self {
            id,
            block,
            value: either(frame, "tool_use_result", "toolUseResult"),
            frame,
            meta: meta.into_iter().find(|meta| meta["id"] == id),
        }
    }

    pub(super) fn value(&self) -> &Value {
        self.value
    }

    pub(super) fn status(&self) -> EntryStatus {
        let ended = self
            .meta
            .map_or(&self.frame["toolCallEnded"], |meta| &meta["call_ended"]);
        let stopped = ended.as_str().is_some_and(|how| how.starts_with("stopped"));
        let refused = self.frame["toolDenialKind"].is_string()
            || self
                .meta
                .is_some_and(|meta| meta["non_execution_kind"].is_string());
        if stopped || refused || self.value["interrupted"] == true {
            EntryStatus::Interrupted
        } else if self.block["is_error"] == true {
            EntryStatus::Failed
        } else {
            EntryStatus::Completed
        }
    }

    /// Whether it only says that a subagent was started.
    pub(super) fn background(&self, call: &ToolCall) -> bool {
        call.category == ToolCategory::Subagent && self.value["status"] == "async_launched"
    }

    /// Adds what it says to its call.
    pub(super) fn fill(&self, call: &mut ToolCall, input: &Value, directories: &[PathBuf]) {
        let said = blocks_text(&self.block["content"]);
        let printed = [text(self.value, "stdout"), text(self.value, "stderr")];
        call.output = if call.category == ToolCategory::Subagent && self.value["content"].is_array()
        {
            blocks_text(&self.value["content"])
        } else if self.value["stdout"].is_string() && self.value["backgroundTaskId"].is_null() {
            let printed: Vec<_> = printed
                .into_iter()
                .filter(|text| !text.is_empty())
                .collect();
            printed.join("\n")
        } else {
            inside(&said, "tool_use_error")
                .map(str::to_owned)
                .unwrap_or(said)
        };
        // What a silent command says to the model, where nothing else tells.
        if call.category == ToolCategory::Run
            && call.output.starts_with('(')
            && call.output.ends_with(" completed with no output)")
        {
            call.output.clear();
        }
        if call.category == ToolCategory::Run && self.value["backgroundTaskId"].is_null() {
            // A failed command starts with its code, and has it nowhere else.
            let code = call.output.strip_prefix("Exit code ").map(|rest| {
                let (code, output) = rest.split_once('\n').unwrap_or((rest, ""));
                (code.trim().parse().ok(), output.to_owned())
            });
            match code {
                Some((Some(code), output)) => {
                    call.exit_code = Some(code);
                    call.output = output;
                }
                _ if self.status() == EntryStatus::Completed => call.exit_code = Some(0),
                _ => {}
            }
        }
        let images = self.block["content"].as_array().into_iter().flatten();
        call.images = images
            .filter(|block| block["type"] == "image")
            .enumerate()
            .map(|(index, block)| image(self.id, index, block))
            .collect();
        if let Some(made) = self.made(input, directories) {
            call.diffs = vec![made];
        }
    }

    /// The change an edit made, as the CLI worked it out.
    fn made(&self, input: &Value, directories: &[PathBuf]) -> Option<ToolDiff> {
        let path = self.value["filePath"].as_str().or(file(input))?;
        let patch = self.value["structuredPatch"].as_array()?;
        let status = if self.value["type"] == "create" {
            GitChangeStatus::Added
        } else {
            GitChangeStatus::Modified
        };
        let mut hunks: Vec<_> = patch.iter().map(hunk).collect();
        // A new file comes without one.
        if hunks.is_empty() {
            let old = text(self.value, "originalFile");
            hunks = text_hunks(old, self.value["content"].as_str()?);
        }
        Some(diff(path, status, hunks, directories))
    }

    /// The Request this call waited for, when the record says that the person answered it.
    pub(super) fn answered(&self, call: &Entry, input: &Value) -> Option<Entry> {
        let decision = &self.frame["permissionDecision"];
        // With a type of reason it was a rule that stood already.
        let by_person =
            text(decision, "source").starts_with("user_") && decision["reasonType"].is_null();
        if !by_person {
            return None;
        }
        let mut content = request(call, input)?;
        let refused = decision["decision"] == "reject";
        let said = blocks_text(&self.block["content"]);
        content.state = match &content.kind {
            RequestKind::Question { .. } if !refused => {
                let answers = self.value["answers"].as_object();
                let answers: Vec<_> = answers
                    .into_iter()
                    .flatten()
                    .filter_map(|(_, answer)| answer.as_str())
                    .collect();
                answered(RequestOutcome::Answered, answers.join("; "))
            }
            RequestKind::PlanReview { .. } if refused => answered(RequestOutcome::Answered, said),
            _ if refused => answered(RequestOutcome::Denied, said),
            _ if decision["source"] == "user_permanent" => {
                answered(RequestOutcome::AlwaysAllowed, String::new())
            }
            _ => answered(RequestOutcome::Allowed, String::new()),
        };
        Some(request_entry(call, content))
    }
}

/// `{"oldStart":1,"oldLines":2,"newStart":1,"newLines":2,"lines":[" one","-two","+three"]}`.
fn hunk(patch: &Value) -> DiffHunk {
    let number = |key: &str| patch[key].as_u64().unwrap_or(0).min(u32::MAX.into()) as u32;
    let (mut old, mut new) = (number("oldStart"), number("newStart"));
    let mut lines = Vec::new();
    for line in patch["lines"].as_array().into_iter().flatten() {
        let line = line.as_str().unwrap_or_default();
        let (kind, text) = match line.split_at_checked(1) {
            Some(("+", text)) => (DiffLineKind::Added, text),
            Some(("-", text)) => (DiffLineKind::Removed, text),
            // `\ No newline at end of file`.
            Some(("\\", _)) => continue,
            Some((" ", text)) => (DiffLineKind::Context, text),
            _ => (DiffLineKind::Context, line),
        };
        let in_old = kind != DiffLineKind::Added;
        let in_new = kind != DiffLineKind::Removed;
        lines.push(DiffLine {
            kind,
            old_number: in_old.then_some(old),
            new_number: in_new.then_some(new),
            text: text.to_owned(),
        });
        old = old.saturating_add(in_old.into());
        new = new.saturating_add(in_new.into());
    }
    DiffHunk {
        old_start: number("oldStart"),
        old_lines: number("oldLines"),
        new_start: number("newStart"),
        new_lines: number("newLines"),
        lines,
    }
}

/// What running the call asks, without its options.
pub(super) fn request(call: &Entry, input: &Value) -> Option<RequestContent> {
    let EntryContent::Tool(tool) = &call.content else {
        return None;
    };
    let kind = match tool.name.as_str() {
        "AskUserQuestion" => RequestKind::Question {
            message: None,
            questions: questions(input),
        },
        "ExitPlanMode" => RequestKind::PlanReview {
            plan: text(input, "plan").to_owned(),
        },
        _ => RequestKind::Permission {
            category: tool.category,
            tool: tool.name.clone(),
            title: tool.title.clone(),
            reason: None,
            input: tool.input.clone(),
            diffs: tool.diffs.clone(),
            call: Some(call.id.clone()),
        },
    };
    Some(RequestContent {
        kind,
        options: Vec::new(),
        blocking: true,
        state: RequestState::Waiting,
    })
}

/// By their place, since the CLI gives them no id.
fn questions(input: &Value) -> Vec<Question> {
    let questions = input["questions"].as_array().into_iter().flatten();
    let some = |value: &Value, key: &str| {
        let text = text(value, key);
        (!text.is_empty()).then(|| text.to_owned())
    };
    questions
        .enumerate()
        .map(|(index, question)| Question {
            id: index.to_string(),
            header: some(question, "header"),
            text: text(question, "question").to_owned(),
            options: question["options"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|option| QuestionOption {
                    id: text(option, "label").to_owned(),
                    label: text(option, "label").to_owned(),
                    description: some(option, "description"),
                    preview: some(option, "preview"),
                })
                .collect(),
            multiple: question["multiSelect"] == true,
            own_words: true,
            format: QuestionFormat::Text,
            secret: false,
            required: true,
        })
        .collect()
}
