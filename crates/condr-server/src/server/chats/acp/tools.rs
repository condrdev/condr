//! What a tool call over ACP does and shows (ADR 0115).

use crate::server::chats::entries::{diff, shown_path, text};
use condr_core::chat::{
    ChatImage, EntryId, EntryStatus, ToolCall, ToolCategory, ToolDiff, parse_unified_diff,
    summary_line,
};
use condr_core::{AcpSpec, DiffHunk, GitChangeStatus, text_hunks};
use serde_json::Value;
use std::path::PathBuf;

/// Adds what an update says to the call it is of: a field it leaves out stays as it was, and
/// so does each of an Agent's own notes. Says whether its diffs and images may be others.
pub(super) fn merge(spec: &AcpSpec, call: &mut Value, update: &Value) -> bool {
    let mut changed = false;
    for (key, value) in update.as_object().into_iter().flatten() {
        match (key.as_str(), value) {
            ("sessionUpdate", _) | (_, Value::Null) => {}
            // A request for permission may leave out what the call told of its input.
            ("rawInput", Value::Object(input))
                if input.is_empty() && !call["rawInput"].is_null() => {}
            ("_meta", notes) => {
                for (key, note) in notes.as_object().into_iter().flatten() {
                    call["_meta"][key] = note.clone();
                }
            }
            ("content", Value::Array(content)) => {
                let is_diff = |item: &&Value| item["type"] == "diff";
                let before = call["content"].as_array().into_iter().flatten();
                // Some end a change with a word on it in the place of its diffs.
                let kept =
                    content.iter().any(|item| is_diff(&item)) || update["status"] == "failed";
                let before = before.filter(is_diff).filter(|_| !kept).cloned();
                let content = Value::Array(before.chain(content.iter().cloned()).collect());
                changed |= call["content"] != content;
                call["content"] = content;
            }
            (name, _) => {
                if name == "title" && call["title"].is_null() {
                    call["firstTitle"] = value.clone();
                }
                changed |= matches!(name, "content" | "kind") && call[name] != *value;
                call[key] = value.clone();
            }
        }
    }
    if spec.writes_input && call["rawInput"].is_null() {
        let written = text(&call["content"][0]["content"], "text");
        if let Ok(input @ Value::Object(_)) = serde_json::from_str(written) {
            call["rawInput"] = input;
        }
    }
    changed
}

/// `None` when it does not say: one without a status has not begun.
pub(super) fn status(call: &Value) -> EntryStatus {
    match call["status"].as_str() {
        None | Some("pending" | "in_progress") => EntryStatus::Running,
        Some("completed") => EntryStatus::Completed,
        Some("failed") => EntryStatus::Failed,
        // Condr's word for a subagent that was interrupted.
        Some("cancelled") => EntryStatus::Interrupted,
        Some(_) => EntryStatus::Unknown,
    }
}

pub(super) fn is_subagent(spec: &AcpSpec, call: &Value) -> bool {
    name(spec, call) == spec.subagent
}

fn name<'a>(spec: &AcpSpec, call: &'a Value) -> &'a str {
    let own = spec.tool_name.and_then(|own| call.pointer(own)?.as_str());
    let named = call["name"].as_str().or(own).or(call["kind"].as_str());
    named.unwrap_or("tool")
}

/// What the call changes in files.
pub(super) fn diffs(spec: &AcpSpec, call: &Value, directories: &[PathBuf]) -> Vec<ToolDiff> {
    let content = call["content"].as_array().into_iter().flatten();
    content
        .filter(|item| item["type"] == "diff")
        .map(|item| {
            let (old, new) = (text(item, "oldText"), text(item, "newText"));
            let status = if old.is_empty() {
                GitChangeStatus::Added
            } else if new.is_empty() && call["kind"] == "delete" {
                GitChangeStatus::Deleted
            } else {
                GitChangeStatus::Modified
            };
            let line = spec
                .extensions
                .and_then(|own| item.pointer(own.diff_line)?.as_u64());
            let hunks = match spec.patch.and_then(|own| call.pointer(own)?.as_str()) {
                Some(patch) => parse_unified_diff(patch),
                None => from_line(line.unwrap_or(1), text_hunks(old, new)),
            };
            diff(text(item, "path"), status, hunks, directories)
        })
        .collect()
}

/// The call as it is shown, for the Entry `id`, with its [`diffs`].
pub(super) fn call(
    spec: &AcpSpec,
    id: &EntryId,
    call: &Value,
    diffs: Vec<ToolDiff>,
    directories: &[PathBuf],
) -> ToolCall {
    let name = name(spec, call);
    let category = if name == spec.subagent {
        ToolCategory::Subagent
    } else {
        category(text(call, "kind"))
    };
    let input = &call["rawInput"];
    let command = call
        .pointer(spec.command)
        .and_then(Value::as_str)
        .filter(|_| category == ToolCategory::Run);
    let description = text(input, "description");
    let content = || call["content"].as_array().into_iter().flatten();

    // An Agent's own title names the tool as well, or not, each in its way.
    let place = call["locations"][0]["path"].as_str();
    let place = place.or_else(|| content().find_map(|item| item["path"].as_str()));
    let mut names = ["path", "file_path"].into_iter();
    let file = names.find_map(|name| input[name].as_str());
    let is_file = matches!(category, ToolCategory::Read | ToolCategory::Edit);
    let place = place.or(file.filter(|_| is_file));
    let place = place.map(|path| shown_path(path.trim_start_matches("./"), directories));
    let title = match category {
        ToolCategory::Subagent => call.pointer(spec.subagent_title).and_then(Value::as_str),
        ToolCategory::Run if !description.is_empty() => Some(description),
        ToolCategory::Run => command,
        ToolCategory::Read | ToolCategory::Edit => place.as_deref(),
        _ => None,
    };
    let title = title
        .or(call["title"].as_str().filter(|title| *title != name))
        .or(Some(description).filter(|said| !said.is_empty()))
        .or(place.as_deref())
        .map_or_else(|| name.to_owned(), summary_line);

    let finished = status(call) != EntryStatus::Running;
    let exit_code = call
        .pointer(spec.exit_code)
        .and_then(Value::as_i64)
        .and_then(|code| i32::try_from(code).ok())
        .filter(|_| finished && category == ToolCategory::Run);
    let mut own = spec.output.iter();
    let own = own.find_map(|own| call.pointer(own)?.as_str());
    let mut output = own.map(str::to_owned).unwrap_or_else(|| {
        // Some repeat in it what the call is, or its end.
        let prompt = command.map(|command| format!("$ {command}"));
        let code = exit_code.map(|code| format!("Exit code: {code}"));
        let said = [command, prompt.as_deref(), code.as_deref()];
        let is_input = |plain: &str| {
            let said = || serde_json::from_str::<Value>(plain);
            spec.writes_input
                && (!finished && plain.starts_with('{') && input.is_null()
                    // One stopped as it ran has failed without a result in its place.
                    || call["rawOutput"].is_null()
                        && said().is_ok_and(|said| said.is_object() && said == *input))
        };
        let mut blocks: Vec<String> = Vec::new();
        for block in content().filter_map(|item| block(&item["content"])) {
            let plain = block.trim();
            let again = blocks.last().is_some_and(|last| last.trim() == plain)
                || said.contains(&Some(plain))
                || !finished && plain == description
                || is_input(plain);
            if !plain.is_empty() && !again {
                blocks.push(block);
            }
        }
        blocks.join("\n")
    });
    if output.is_empty() && diffs.is_empty() && call["content"].is_null() {
        // As MCP has a result, or a text alone.
        let raw = &call["rawOutput"];
        let blocks = raw["content"].as_array().into_iter().flatten();
        let blocks: Vec<_> = blocks.filter_map(block).collect();
        output = match raw.as_str() {
            Some(raw) => raw.to_owned(),
            None => blocks.join("\n"),
        };
    }

    ToolCall {
        category,
        name: name.to_owned(),
        title,
        input: match command {
            Some(command) => command.to_owned(),
            // The change says it all.
            None if diffs.iter().any(|diff| !diff.hunks.is_empty()) => String::new(),
            None => arguments(input),
        },
        output,
        images: images(call)
            .enumerate()
            .map(|(index, content)| image(id, index, content))
            .collect(),
        diffs,
        exit_code,
    }
}

fn category(kind: &str) -> ToolCategory {
    match kind {
        "read" => ToolCategory::Read,
        "edit" | "delete" | "move" => ToolCategory::Edit,
        "execute" => ToolCategory::Run,
        "search" => ToolCategory::Search,
        "fetch" => ToolCategory::Fetch,
        _ => ToolCategory::Other,
    }
}

fn arguments(input: &Value) -> String {
    let mut input = input.clone();
    if input.is_null() || input.as_object().is_some_and(serde_json::Map::is_empty) {
        return String::new();
    }
    // The CLI's record may have them in another order.
    input.sort_all_objects();
    serde_json::to_string_pretty(&input).unwrap_or_default()
}

/// The text of a content block, or what stands for one that has none.
pub(super) fn block(content: &Value) -> Option<String> {
    let said = match text(content, "type") {
        "text" => text(content, "text"),
        "resource_link" => text(content, "uri"),
        "resource" => {
            let resource = &content["resource"];
            resource["text"].as_str().unwrap_or(text(resource, "uri"))
        }
        _ => return None,
    };
    Some(said.to_owned())
}

/// The images a call gave.
pub(super) fn images(call: &Value) -> impl Iterator<Item = &Value> {
    let content = call["content"].as_array().into_iter().flatten();
    content
        .map(|item| &item["content"])
        .filter(|content| content["type"] == "image")
}

/// The `index`th image of the Entry `entry`, whose id finds it in the conversation again.
pub(super) fn image(entry: &EntryId, index: usize, content: &Value) -> ChatImage {
    let data = text(content, "data").trim_end_matches('=').len() as u64;
    ChatImage {
        id: format!("{entry}:{index}"),
        mime: text(content, "mimeType").to_owned(),
        name: None,
        bytes: data * 3 / 4,
    }
}

fn from_line(line: u64, mut hunks: Vec<DiffHunk>) -> Vec<DiffHunk> {
    let before = u32::try_from(line.saturating_sub(1)).unwrap_or(0);
    for hunk in &mut hunks {
        for start in [&mut hunk.old_start, &mut hunk.new_start] {
            *start = start.saturating_add(before);
        }
        for line in &mut hunk.lines {
            for number in [&mut line.old_number, &mut line.new_number] {
                *number = number.map(|number| number.saturating_add(before));
            }
        }
    }
    hunks
}
