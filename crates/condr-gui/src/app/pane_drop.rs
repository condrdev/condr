//! Files dropped onto a terminal Pane or a Chat (ADR 0096, ADR 0115): from the system's file
//! manager or the Files and Changes rows, their paths go in as typed text. A remote Pane's
//! Device gets the system's files first, through `transfers`, and the paths they land at go in
//! once all are there. Insert Path in those rows' menus writes through here too.

use super::*;
use rust_i18n::t;
use std::path::PathBuf;

/// A Files or Changes row on its way to a terminal Pane, which takes its path.
pub(super) struct DraggedEntry {
    pub(super) key: ConnectionKey,
    /// Where the entry is on the Device, as the Pane's shell names it.
    pub(super) path: String,
}

/// Lets a Files or Changes row be dragged onto a terminal Pane, carrying `absolute`, the
/// entry's path on the Device; a row whose Workspace is not known yet stays put.
pub(super) fn draggable_entry(
    row: Stateful<Div>,
    key: ConnectionKey,
    absolute: Option<PathBuf>,
    name: &str,
    directory: bool,
) -> Stateful<Div> {
    let Some(absolute) = absolute else {
        return row;
    };
    let name = SharedString::from(name.to_owned());
    let entry = DraggedEntry {
        key,
        path: absolute.to_string_lossy().into_owned(),
    };
    row.on_drag(entry, move |_, offset, _, cx| {
        cx.stop_propagation();
        let icon = if directory {
            IconName::Folder
        } else {
            IconName::FileText
        };
        let name = name.clone();
        cx.new(|_| crate::widgets::drag_preview::DragPreview {
            icon: Some(icon),
            name,
            offset,
        })
    })
}

/// `path` as typed into a terminal: quoted only when a shell would split or expand it, and
/// followed by a space so typing can go on. A Windows path, one with a drive or a UNC
/// prefix, takes double quotes, which cmd and PowerShell both read; any other the POSIX
/// single quotes, inert in POSIX shells and PowerShell alike, a quote inside them the
/// `'\''` idiom.
pub(super) fn shell_path_text(path: &str) -> String {
    let bytes = path.as_bytes();
    let windows = path.starts_with(r"\\")
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':');
    if windows {
        // shortcut: inside double quotes PowerShell still expands `$` and escapes with a
        // backtick, and cmd expands `%VAR%`; quote per shell once Condr knows a Pane's.
        let needs_quotes = path
            .chars()
            .any(|c| c.is_whitespace() || "&()[]{}^=;!'+,`~$%@#".contains(c));
        return if needs_quotes {
            format!("\"{path}\" ")
        } else {
            format!("{path} ")
        };
    }
    let needs_quotes = path
        .chars()
        .any(|c| c.is_whitespace() || "\"'$&|;<>()*?[]{}!#~^`\\".contains(c));
    if needs_quotes {
        format!("'{}' ", path.replace('\'', "'\\''"))
    } else {
        format!("{path} ")
    }
}

/// The layer over a terminal Pane that takes drops: it outlines the Pane while something
/// droppable is over it, and draws nothing otherwise. It neither blocks nor answers the
/// pointer, so the Pane underneath keeps its clicks, selection and links.
pub(super) fn drop_target(
    owner: WeakEntity<Condr>,
    key: ConnectionKey,
    pane_id: PaneId,
    focus: FocusHandle,
) -> Stateful<Div> {
    // A drop targets the Pane as a click does, so typing goes on there.
    let target = {
        let owner = owner.clone();
        move |window: &mut Window, cx: &mut App| {
            let accepted = owner
                .update(cx, |app, cx| {
                    // A Member's Chat is in its group chat's Pane.
                    let pane = app.group_around(key, pane_id);
                    app.press_pane(key, pane, window, cx)
                })
                .unwrap_or(false);
            if accepted {
                focus.focus(window, cx);
            }
        }
    };
    let entry_target = target.clone();
    let entry_owner = owner.clone();
    div()
        .id("terminal-drop-target")
        .debug_selector(move || format!("terminal-drop-{}", pane_id.as_u64()))
        .absolute()
        .inset_0()
        .rounded(super::dock::PANE_RADIUS)
        .border_2()
        .border_color(gpui_kit::transparent_black())
        // A row of another Device's Workspace names nothing here.
        .can_drop(move |dragged, _, _| {
            dragged
                .downcast_ref::<DraggedEntry>()
                .is_none_or(|entry| entry.key == key)
        })
        .drag_over::<ExternalPaths>(|style, _, _, cx| style.border_color(cx.theme().primary))
        .drag_over::<DraggedEntry>(|style, _, _, cx| style.border_color(cx.theme().primary))
        .on_drop(move |paths: &ExternalPaths, window, cx| {
            target(window, cx);
            let paths = paths.paths().to_vec();
            let _ = owner.update(cx, |app, cx| {
                app.drop_files_on_pane(key, pane_id, paths, cx)
            });
        })
        .on_drop(move |entry: &DraggedEntry, window, cx| {
            entry_target(window, cx);
            let path = entry.path.clone();
            let _ = entry_owner.update(cx, |app, cx| app.insert_paths(key, pane_id, &[path], cx));
        })
}

impl Condr {
    /// Writes `paths` into a terminal Pane as one paste, bracketed when its program asks,
    /// each quoted as its shell needs; nothing when the Pane is gone or has exited. A Chat's
    /// message names them as they are.
    pub(super) fn insert_paths(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        paths: &[String],
        cx: &mut Context<Self>,
    ) {
        let live = self.connection(key).is_some_and(|connection| {
            connection
                .session()
                .is_some_and(|session| session.workspace_for_pane(pane_id).is_some())
                && !connection.model.exited().contains(&pane_id)
        });
        if !live || paths.is_empty() || self.insert_in_chat(key, pane_id, paths, cx) {
            return;
        }
        let text = paths.iter().map(|path| shell_path_text(path)).collect();
        self.terminal_command(key, pane_id, TerminalCommand::Paste(text));
    }

    /// Files from the system's file manager onto a Pane: their own paths on this machine,
    /// or, on another Device, uploaded into its Workspace's drops directory first. A remote
    /// Device takes no folders. An image dropped on a Chat goes into its message.
    pub(super) fn drop_files_on_pane(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let paths = self.attach_dropped_images(key, pane_id, paths, cx);
        let Some(connection) = self.connection(key).filter(|_| !paths.is_empty()) else {
            return;
        };
        if connection.status != ConnectionStatus::Connected {
            let error = t!("transfers.not_connected", device = connection.label);
            return self.report_error(error, cx);
        }
        if connection.endpoint.as_local_path().is_some() {
            let paths: Vec<String> = paths
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect();
            return self.insert_paths(key, pane_id, &paths, cx);
        }
        let Some(workspace) = connection
            .session()
            .and_then(|session| session.workspace_for_pane(pane_id))
            .map(condr_core::Workspace::id)
        else {
            return;
        };
        let (folders, files): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| path.is_dir());
        for folder in folders {
            let name = folder.file_name().unwrap_or_default().to_string_lossy();
            self.report_error(t!("transfers.folder_refused", name = name), cx);
        }
        if !files.is_empty() {
            self.queue_drops(key, pane_id, workspace, files, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::shell_path_text;

    #[test]
    fn paths_are_quoted_only_when_a_shell_would_split_or_expand_them() {
        assert_eq!(
            shell_path_text("/home/me/src/main.rs"),
            "/home/me/src/main.rs "
        );
        assert_eq!(
            shell_path_text("/Users/me/Screenshot 1.png"),
            "'/Users/me/Screenshot 1.png' "
        );
        // Single quotes keep expansions inert, which double quotes would not.
        assert_eq!(shell_path_text("/tmp/a$(id).txt"), "'/tmp/a$(id).txt' ");
        assert_eq!(
            shell_path_text("/tmp/say \"hi\".txt"),
            "'/tmp/say \"hi\".txt' "
        );
        assert_eq!(shell_path_text("/tmp/it's.md"), "'/tmp/it'\\''s.md' ");
        // zsh's extendedglob negates with `^`.
        assert_eq!(shell_path_text("/tmp/v1^final.png"), "'/tmp/v1^final.png' ");
        // A backslash is a name's own character on a POSIX machine.
        assert_eq!(shell_path_text(r"/tmp/a\b"), r"'/tmp/a\b' ");
    }

    #[test]
    fn windows_paths_take_double_quotes_and_only_when_needed() {
        assert_eq!(
            shell_path_text(r"C:\Users\me\notes.md"),
            r"C:\Users\me\notes.md "
        );
        assert_eq!(
            shell_path_text(r"C:\Users\me\My Notes\a.md"),
            r#""C:\Users\me\My Notes\a.md" "#
        );
        assert_eq!(shell_path_text(r"d:\src\a&b.rs"), r#""d:\src\a&b.rs" "#);
        assert_eq!(
            shell_path_text(r"\\server\share\a b.txt"),
            r#""\\server\share\a b.txt" "#
        );
    }
}
