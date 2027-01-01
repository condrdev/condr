//! What the GUI draws alike in more than one feature: rows, placeholders, icons, menus and
//! dialogs. A widget draws, at least two features use it, and it depends on no feature and
//! not on the root entity; `tests::widgets_depend_on_no_feature` holds the line.

pub(crate) mod agent_menu;
pub(crate) mod avatar;
pub(crate) mod choice;
pub(crate) mod chooser;
pub(crate) mod code_diff;
pub(crate) mod device_menu;
pub(crate) mod dialogs;
pub(crate) mod drag_preview;
pub(crate) mod dropdown;
pub(crate) mod file_icons;
pub(crate) mod format;
pub(crate) mod git_marks;
pub(crate) mod icons;
pub(crate) mod list_row;
pub(crate) mod pages;
pub(crate) mod placeholders;
pub(crate) mod problem_box;
pub(crate) mod sidebar_list;
pub(crate) mod slide;
pub(crate) mod spinner;
pub(crate) mod viewer_header;

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// Every `.rs` file under `directory`, its subdirectories too.
    fn sources(directory: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(directory).expect("src/widgets is readable") {
            let path = entry.expect("src/widgets is readable").path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                out.push(path);
            }
        }
    }

    /// What a line of code names that a widget must not: a feature (`app::`), the root
    /// entity (`Condr`), or the features' shared imports (`use super::*`). Comments are
    /// left out, so a doc comment may still say Condr.
    fn forbidden(line: &str) -> Option<&'static str> {
        let code = line.trim_start();
        if code.starts_with("//") {
            return None;
        }
        let names_condr = code.match_indices("Condr").any(|(index, _)| {
            let word = |character: char| character.is_alphanumeric() || character == '_';
            !code[..index].ends_with(word) && !code[index + "Condr".len()..].starts_with(word)
        });
        if code.contains("app::") {
            Some("app::")
        } else if names_condr {
            Some("Condr")
        } else if code.contains("use super::*") {
            Some("use super::*")
        } else {
            None
        }
    }

    #[test]
    fn widgets_depend_on_no_feature() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        // This file only declares the widgets, and its own test names what it looks for.
        let mut files = Vec::new();
        sources(&root.join("widgets"), &mut files);
        assert!(!files.is_empty());
        let mut found = Vec::new();
        for file in files {
            let text = std::fs::read_to_string(&file).expect("a widget is readable");
            for (number, line) in text.lines().enumerate() {
                if let Some(name) = forbidden(line) {
                    let file = file.strip_prefix(&root).unwrap_or(&file).display();
                    found.push(format!("{file}:{}: {name}", number + 1));
                }
            }
        }
        assert!(
            found.is_empty(),
            "widgets name a feature:\n{}",
            found.join("\n")
        );
    }

    #[test]
    fn the_check_sees_a_feature_but_not_a_comment_or_a_longer_name() {
        assert_eq!(forbidden("use crate::app::tasks;"), Some("app::"));
        assert_eq!(forbidden("    owner: WeakEntity<Condr>,"), Some("Condr"));
        assert_eq!(forbidden("use super::*;"), Some("use super::*"));
        assert_eq!(forbidden("/// Condr's own icons"), None);
        assert_eq!(forbidden("pub(crate) enum CondrIconName {"), None);
    }
}
