//! What one of Codex's items says, as an Entry's content (ADR 0115).

use super::wire::{Block, Change, CommandItem, Input, Item, Kind};
use crate::server::chats::entries::marker_summary;
use condr_core::chat::{
    ChatImage, EntryContent, EntryId, EntryStatus, Marker, MarkerKind, MessageId, MessagePart,
    ToolCall, ToolCategory, ToolDiff, UserMessage, diff_stat, parse_unified_diff, plain_text,
    summary_line, valid_image_id,
};
use condr_core::{GitChangeStatus, text_hunks};
use serde_json::Value;
use std::path::Path;

/// The Chat's directory, in every spelling Codex may give it.
#[derive(Clone, Debug, Default)]
pub(super) struct Roots(pub Vec<String>);

impl Roots {
    /// `path` as the Chat shows it: relative to its directory where it is inside it.
    pub(super) fn shown(&self, path: &str) -> String {
        let inside = self.0.iter().find_map(|root| {
            path.strip_prefix(root.trim_end_matches(['/', '\\']))?
                .strip_prefix(['/', '\\'])
        });
        let shown = inside.unwrap_or(path);
        if cfg!(windows) && inside.is_some() {
            shown.replace('\\', "/")
        } else {
            shown.to_owned()
        }
    }
}

/// How a status Codex gives to an item reads; one it added since is unknown.
pub(super) fn status(name: &str) -> EntryStatus {
    match name {
        "inProgress" => EntryStatus::Running,
        "completed" => EntryStatus::Completed,
        "failed" => EntryStatus::Failed,
        "declined" | "interrupted" => EntryStatus::Interrupted,
        _ => EntryStatus::Unknown,
    }
}

/// A tool call's content, its status and its summary; `None` for an item that is no tool.
pub(super) fn tool(item: &Item, roots: &Roots) -> Option<(ToolCall, EntryStatus)> {
    let plain = |category, name: &str, title: String| ToolCall {
        category,
        name: name.to_owned(),
        title,
        input: String::new(),
        output: String::new(),
        diffs: Vec::new(),
        images: Vec::new(),
        exit_code: None,
    };
    // An item without a status of its own is over once it says when.
    let over = if item.completed.is_some() {
        EntryStatus::Completed
    } else {
        EntryStatus::Running
    };
    Some(match &item.kind {
        Kind::Command(command) => {
            let (category, title) = what(command, roots);
            (
                ToolCall {
                    input: script(&command.command),
                    output: command.aggregated_output.clone().unwrap_or_default(),
                    exit_code: command.exit_code,
                    // The name Codex's own hooks have for it, which a terminal's `detail` shows.
                    ..plain(category, "Bash", title)
                },
                status(&command.status),
            )
        }
        Kind::Files(files) => {
            let diffs: Vec<ToolDiff> = files
                .changes
                .iter()
                .map(|change| diff(change, roots))
                .collect();
            let paths: Vec<&str> = diffs.iter().map(|diff| diff.path.as_str()).collect();
            let title = paths.join(", ");
            (
                ToolCall {
                    diffs,
                    ..plain(ToolCategory::Edit, "apply_patch", title)
                },
                status(&files.status),
            )
        }
        Kind::Mcp(mcp) => {
            let result = mcp.result.clone().unwrap_or_default();
            let mut output = texts(&result.content);
            if output.is_empty()
                && let Some(structured) = &result.structured_content
            {
                output = pretty(structured);
            }
            if let Some(error) = &mcp.error {
                output.push_str(&error.message);
            }
            (
                ToolCall {
                    input: pretty(&mcp.arguments),
                    output,
                    images: images(item).into_iter().map(|(image, _)| image).collect(),
                    ..plain(
                        ToolCategory::Other,
                        &mcp.tool,
                        format!("{}: {}", mcp.server, mcp.tool),
                    )
                },
                status(&mcp.status),
            )
        }
        Kind::Dynamic(dynamic) => (
            ToolCall {
                input: pretty(&dynamic.arguments),
                output: texts(dynamic.content_items.as_deref().unwrap_or_default()),
                images: images(item).into_iter().map(|(image, _)| image).collect(),
                ..plain(
                    ToolCategory::Other,
                    &dynamic.tool,
                    match &dynamic.namespace {
                        Some(namespace) => format!("{namespace}: {}", dynamic.tool),
                        None => dynamic.tool.clone(),
                    },
                )
            },
            match dynamic.success {
                Some(false) => EntryStatus::Failed,
                _ => status(&dynamic.status),
            },
        ),
        Kind::Agent(agent) => (
            ToolCall {
                input: agent.prompt.clone().unwrap_or_default(),
                ..plain(
                    if agent.tool == "spawnAgent" {
                        ToolCategory::Subagent
                    } else {
                        ToolCategory::Other
                    },
                    &agent.tool,
                    summary_line(agent.prompt.as_deref().unwrap_or(&agent.tool)),
                )
            },
            status(&agent.status),
        ),
        Kind::Activity(activity) => {
            let name = activity.agent_path.rsplit('/').next().unwrap_or_default();
            let (category, status) = match activity.kind.as_str() {
                // The agent it started is at work until its own thread says otherwise.
                "started" => (ToolCategory::Subagent, EntryStatus::Running),
                "interacted" => (ToolCategory::Other, over),
                _ => return None,
            };
            (plain(category, "subagent", name.replace('_', " ")), status)
        }
        Kind::Search(search) => {
            let action = search.action.clone().unwrap_or_default();
            let title = match (action.url, action.pattern) {
                (Some(url), Some(pattern)) => format!("{pattern} ({url})"),
                (Some(url), None) => url,
                _ => search.query.clone(),
            };
            (plain(ToolCategory::Fetch, "web_search", title), over)
        }
        Kind::View(view) => (
            ToolCall {
                images: images(item).into_iter().map(|(image, _)| image).collect(),
                ..plain(ToolCategory::Read, "view_image", roots.shown(&view.path))
            },
            over,
        ),
        Kind::Image(image) => (
            ToolCall {
                input: image.revised_prompt.clone().unwrap_or_default(),
                images: images(item).into_iter().map(|(image, _)| image).collect(),
                ..plain(
                    ToolCategory::Other,
                    "image_generation",
                    summary_line(image.revised_prompt.as_deref().unwrap_or_default()),
                )
            },
            match image.status.as_str() {
                "failed" => EntryStatus::Failed,
                _ => over,
            },
        ),
        Kind::Sleep(sleep) => (
            plain(
                ToolCategory::Other,
                "sleep",
                format!("{} s", sleep.duration_ms as f64 / 1000.0),
            ),
            over,
        ),
        Kind::Output(output) => (
            ToolCall {
                output: match &output.output {
                    Value::String(text) => text.clone(),
                    other => texts(&super::wire::read::<Vec<Block>>(other.clone())),
                },
                ..plain(ToolCategory::Other, &output.name, output.name.clone())
            },
            over,
        ),
        _ => return None,
    })
}

/// The one line that says a tool call.
pub(super) fn tool_summary(tool: &ToolCall) -> String {
    let said = [&tool.title, &tool.input, &tool.name];
    summary_line(said.into_iter().find(|text| !text.is_empty()).unwrap())
}

/// A marker's content and summary, for the items that are one line in the conversation.
pub(super) fn marker(item: &Item) -> Option<(EntryContent, String)> {
    let (kind, text) = match &item.kind {
        Kind::Compaction => (MarkerKind::Compacted, String::new()),
        Kind::ReviewBegan(review) => (
            MarkerKind::Notice,
            format!("Code review: {}", review.review),
        ),
        Kind::Hook(hook) => (
            MarkerKind::Notice,
            hook.fragments
                .iter()
                .map(|fragment| fragment.text.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => return None,
    };
    let summary = marker_summary(kind, &text);
    Some((
        EntryContent::Marker(Marker {
            kind,
            text,
            by: None,
        }),
        summary,
    ))
}

/// The user's message, and the Entry's id: the message's own where it has one, which the
/// Chat's Entry for it has too.
pub(super) fn message_id(item: &Item) -> (EntryId, Option<MessageId>) {
    let Kind::User(user) = &item.kind else {
        return (EntryId::new(&item.id), None);
    };
    match user.client_id.as_deref().map(str::parse::<MessageId>) {
        Some(Ok(id)) => (EntryId::new(id.to_string()), Some(id)),
        _ => (EntryId::new(&item.id), None),
    }
}

pub(super) fn user(item: &Item, steered: bool) -> Option<(UserMessage, String)> {
    let Kind::User(user) = &item.kind else {
        return None;
    };
    let mut images = images(item).into_iter().map(|(image, _)| image);
    let parts: Vec<MessagePart> = user
        .content
        .iter()
        .filter_map(|input| match input.kind.as_str() {
            "text" => Some(MessagePart::Text(input.text.clone())),
            // Of one kept in a store of its own Codex gives only a name.
            "image" | "localImage" if input_image(input).is_none() => {
                Some(MessagePart::Text("[image]".to_owned()))
            }
            "image" | "localImage" => images.next().map(MessagePart::Image),
            // Named in the text beside them.
            "skill" | "mention" => None,
            other => Some(MessagePart::Text(format!("[{other}]"))),
        })
        .collect();
    let summary = summary_line(&plain_text(&parts));
    let message = UserMessage {
        id: message_id(item).1,
        sender: None,
        parts,
        steered,
        unconfirmed: false,
    };
    Some((message, summary))
}

/// Where an image's bytes are.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Source {
    Base64(String),
    File(String),
}

/// Every image of an item, in order, with a name a Stream can ask for it by.
pub(super) fn images(item: &Item) -> Vec<(ChatImage, Source)> {
    let sources: Vec<(String, Source)> = match &item.kind {
        Kind::User(user) => user.content.iter().filter_map(input_image).collect(),
        Kind::Mcp(mcp) => blocks(mcp.result.as_ref().map_or(&[], |result| &result.content)),
        Kind::Dynamic(dynamic) => blocks(dynamic.content_items.as_deref().unwrap_or_default()),
        Kind::View(view) => vec![file(&view.path)],
        Kind::Image(image) => match (&image.saved_path, &image.result) {
            (Some(path), _) => vec![file(path)],
            (None, Some(result)) if !result.is_empty() => {
                vec![("image/png".to_owned(), Source::Base64(result.clone()))]
            }
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let entry = message_id(item).0;
    sources
        .into_iter()
        .enumerate()
        .filter_map(|(index, (mime, source))| {
            let id = format!("{entry}:{index}");
            let (name, bytes) = match &source {
                Source::Base64(data) => (None, data.len() as u64 / 4 * 3),
                Source::File(path) => (
                    path.rsplit(['/', '\\']).next().map(str::to_owned),
                    std::fs::metadata(path).map_or(0, |file| file.len()),
                ),
            };
            let image = ChatImage {
                id,
                mime,
                name,
                bytes,
            };
            valid_image_id(&image.id).then_some((image, source))
        })
        .collect()
}

fn input_image(input: &Input) -> Option<(String, Source)> {
    match input.kind.as_str() {
        "image" => Some(data_url(input.url.as_deref()?)?),
        "localImage" => Some(file(input.path.as_deref()?)),
        _ => None,
    }
}

fn blocks(blocks: &[Block]) -> Vec<(String, Source)> {
    blocks
        .iter()
        .filter_map(|block| match block.kind.as_str() {
            "image" => Some((
                block.mime_type.clone()?,
                Source::Base64(block.data.clone()?),
            )),
            "inputImage" => data_url(block.image_url.as_deref()?),
            _ => None,
        })
        .collect()
}

fn data_url(url: &str) -> Option<(String, Source)> {
    let (mime, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
    Some((mime.to_owned(), Source::Base64(data.to_owned())))
}

fn file(path: &str) -> (String, Source) {
    let extension = Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mime = match extension.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "image/png",
    };
    (mime.to_owned(), Source::File(path.to_owned()))
}

fn texts(blocks: &[Block]) -> String {
    let texts: Vec<&str> = blocks
        .iter()
        .filter_map(|block| block.text.as_deref())
        .collect();
    texts.join("\n")
}

pub(super) fn pretty(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        value => serde_json::to_string_pretty(value).unwrap_or_default(),
    }
}

pub(super) fn diff(change: &Change, roots: &Roots) -> ToolDiff {
    // Of a file added or deleted Codex gives the text, and a diff only of a changed one.
    let (status, hunks) = match change.kind.kind.as_str() {
        "add" => (GitChangeStatus::Added, text_hunks("", &change.diff)),
        "delete" => (GitChangeStatus::Deleted, text_hunks(&change.diff, "")),
        _ => (
            match change.kind.move_path {
                Some(_) => GitChangeStatus::Renamed,
                None => GitChangeStatus::Modified,
            },
            parse_unified_diff(&change.diff),
        ),
    };
    let path = roots.shown(&change.path);
    let moved = change.kind.move_path.as_deref().map(|to| roots.shown(to));
    let (path, old_path) = match moved {
        Some(to) => (to, Some(path)),
        None => (path, None),
    };
    ToolDiff {
        path,
        old_path,
        status,
        stat: diff_stat(&hunks),
        hunks,
    }
}

/// Whether a command only reads or searches, as Codex took it apart, and what.
fn what(command: &CommandItem, roots: &Roots) -> (ToolCategory, String) {
    let actions = &command.command_actions;
    let all = |kinds: &[&str]| {
        !actions.is_empty()
            && actions
                .iter()
                .all(|action| kinds.contains(&action.kind.as_str()))
    };
    let named = |of: fn(&super::wire::Action) -> Option<&str>| {
        let mut names: Vec<String> = actions
            .iter()
            .filter_map(|action| of(action).map(|name| roots.shown(name)))
            .collect();
        names.dedup();
        names.join(", ")
    };
    if all(&["read"]) {
        let read = named(|action| action.path.as_deref().or(action.name.as_deref()));
        (ToolCategory::Read, read)
    } else if all(&["search", "listFiles"]) {
        let searched = named(|action| action.query.as_deref().or(action.path.as_deref()));
        (ToolCategory::Search, searched)
    } else {
        (ToolCategory::Run, summary_line(&script(&command.command)))
    }
}

/// The command as the Agent wrote it: Codex reports the shell it runs it in as well, and
/// quotes it for that.
pub(super) fn script(command: &str) -> String {
    let mut words = match words(command) {
        Some(words) => words,
        None => return command.to_owned(),
    };
    let [shell, flags @ .., _] = words.as_slice() else {
        return command.to_owned();
    };
    let shell = shell.rsplit(['/', '\\']).next().unwrap_or_default();
    let flags: Vec<_> = flags.iter().map(String::as_str).collect();
    let runs_the_last = match shell.trim_end_matches(".exe") {
        "sh" | "bash" | "zsh" | "dash" | "fish" => matches!(flags[..], ["-c" | "-lc"]),
        "pwsh" | "powershell" => matches!(flags[..], ["-Command"] | ["-NoProfile", "-Command"]),
        "cmd" => flags == ["/c"],
        _ => false,
    };
    match words.pop() {
        Some(script) if runs_the_last => script,
        _ => command.to_owned(),
    }
}

/// The words a POSIX shell makes of `text`; `None` for a quote left open.
fn words(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = text.chars();
    while let Some(next) = chars.next() {
        match next {
            ' ' | '\t' | '\n' => words.extend(word.take()),
            '\'' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '\'' => break,
                        other => word.push(other),
                    }
                }
            }
            '"' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => match chars.next()? {
                            escaped @ ('"' | '\\' | '$' | '`') => word.push(escaped),
                            other => word.extend(['\\', other]),
                        },
                        other => word.push(other),
                    }
                }
            }
            '\\' => word.get_or_insert_default().push(chars.next()?),
            other => word.get_or_insert_default().push(other),
        }
    }
    words.extend(word);
    Some(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shell_around_a_command_is_left_out() {
        assert_eq!(script("/bin/zsh -lc 'echo out'"), "echo out");
        assert_eq!(script("/bin/bash -lc ls"), "ls");
        assert_eq!(
            script(r#"bash -lc "echo 'a' \"b\" \$c""#),
            "echo 'a' \"b\" $c"
        );
        assert_eq!(script("bash -lc 'echo '\"'\"'x'\"'\"''"), "echo 'x'");
        assert_eq!(
            script(r#""C:\\Program Files\\PowerShell\\7\\pwsh.exe" -Command "Get-Item 'a\\b'""#),
            r"Get-Item 'a\b'"
        );
        assert_eq!(script("powershell.exe -NoProfile -Command ls"), "ls");
        assert_eq!(script("cmd.exe /c 'dir /b'"), "dir /b");
        // Anything else stays as it came.
        for other in [
            "bash -lc 'a' b",
            "bash x",
            "pwsh -File x",
            "python -c 'x'",
            "echo 'open",
            "ls -l",
            "",
        ] {
            assert_eq!(script(other), other);
        }
    }

    #[test]
    fn only_a_path_inside_the_directory_is_shown_relative() {
        let roots = Roots(vec!["/work".into(), "/real/work/".into()]);
        assert_eq!(roots.shown("/work/src/a.rs"), "src/a.rs");
        assert_eq!(roots.shown("/real/work/a.rs"), "a.rs");
        assert_eq!(roots.shown("/workshop/a.rs"), "/workshop/a.rs");
        assert_eq!(roots.shown("/work"), "/work");
        assert_eq!(roots.shown("b.rs"), "b.rs");
    }
}
