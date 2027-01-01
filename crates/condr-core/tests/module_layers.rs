//! condr-core's modules depend in one direction (docs/code-organization.md): each module
//! names only modules below it in `LAYERS`. Code behind `runtime` sits above all the
//! vocabulary and may also use `protocol`. A new top-level module fails here until it
//! is given a place.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

/// Bottom to top. The crate root's own items (`build_identity`) sit below them all.
const LAYERS: &[&str] = &[
    "uri",
    "network",
    "clone",
    "process_tree",
    "agent",
    "session",
    "files",
    "git",
    "chat",
    "task",
    "team",
    "group",
    "terminal",
    "protocol",
    "paths",
    "config",
    "update",
    "repository_commands",
    "machine",
];

/// The terminal view's columns are protocol and stay beside its hyperlink interning
/// (ADR 0028, ADR 0039).
const EXCEPTIONS: &[(&str, &str)] = &[("terminal/view/wire.rs", "protocol")];

#[test]
fn modules_depend_only_on_the_layers_below_them() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let lib = fs::read_to_string(src.join("lib.rs")).unwrap();
    let rank: HashMap<&str, usize> = LAYERS.iter().enumerate().map(|(i, m)| (*m, i)).collect();
    let roots = root_exports(&strip(&lib));

    let mut violations = Vec::new();
    for declared in declared_modules(&lib) {
        let Some(&own) = rank.get(declared.name.as_str()) else {
            violations.push(format!("`{}` has no place in LAYERS", declared.name));
            continue;
        };
        let file = module_file(&src, &declared.name);
        for (path, runtime) in files_of(&file, declared.runtime) {
            let relative = path
                .strip_prefix(&src)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let text = strip(&fs::read_to_string(&path).unwrap());
            for (line, target) in references(&text, &roots) {
                if target == declared.name || target == "lib" {
                    continue;
                }
                let Some(&other) = rank.get(target.as_str()) else {
                    continue;
                };
                let allowed = other < own
                    || (runtime && target == "protocol")
                    || EXCEPTIONS.contains(&(relative.as_str(), target.as_str()));
                if !allowed {
                    violations.push(format!(
                        "src/{relative}:{line}: {} uses {target}, which sits above it",
                        declared.name
                    ));
                }
            }
        }
    }
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

struct Declared {
    name: String,
    runtime: bool,
}

/// `mod` lines outside test code, and whether `runtime` gates them; read from the source
/// as written, since stripping literals would blank `feature = "runtime"`.
fn declared_modules(text: &str) -> Vec<Declared> {
    let lines: Vec<&str> = text.lines().collect();
    let mut modules = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let line = line.trim();
        let Some(name) = line
            .strip_prefix("mod ")
            .or_else(|| line.strip_prefix("pub mod "))
            .or_else(|| line.strip_prefix("pub(crate) mod "))
            .and_then(|rest| rest.strip_suffix(';'))
        else {
            continue;
        };
        let attributes = lines[..index]
            .iter()
            .rev()
            .map(|line| line.trim())
            .take_while(|line| line.starts_with("#["))
            .collect::<Vec<_>>();
        if attributes.iter().any(|attribute| is_test_only(attribute)) {
            continue;
        }
        modules.push(Declared {
            name: name.to_string(),
            runtime: attributes
                .iter()
                .any(|attribute| attribute.contains("feature = \"runtime\"")),
        });
    }
    modules
}

fn is_test_only(attribute: &str) -> bool {
    attribute.starts_with("#[cfg(test)") || attribute.starts_with("#[cfg(all(test")
}

fn module_file(dir: &Path, name: &str) -> PathBuf {
    let file = dir.join(format!("{name}.rs"));
    if file.exists() {
        file
    } else {
        dir.join(name).join("mod.rs")
    }
}

/// The module's file and every file under it it declares outside test code, each with
/// whether `runtime` gates it there or above.
fn files_of(file: &Path, runtime: bool) -> Vec<(PathBuf, bool)> {
    let mut files = vec![(file.to_path_buf(), runtime)];
    let children = if file.file_name().is_some_and(|name| name == "mod.rs") {
        file.parent().unwrap().to_path_buf()
    } else {
        file.with_extension("")
    };
    let text = fs::read_to_string(file).unwrap();
    for child in declared_modules(&text) {
        let path = module_file(&children, &child.name);
        if path.exists() {
            files.extend(files_of(&path, runtime || child.runtime));
        }
    }
    files
}

/// What `lib.rs` re-exports at the root, by the name it is reached as, with the
/// top-level module it comes from.
fn root_exports(lib: &str) -> HashMap<String, String> {
    let mut exports = HashMap::new();
    for statement in lib.split(';') {
        let statement = statement.trim();
        let Some(tree) = statement
            .lines()
            .map(str::trim)
            .filter(|line| !line.starts_with("#["))
            .collect::<Vec<_>>()
            .join(" ")
            .strip_prefix("pub use ")
            .map(str::to_string)
        else {
            continue;
        };
        let (module, rest) = tree.split_once("::").unwrap_or((tree.as_str(), ""));
        for leaf in leaves(rest) {
            exports.insert(leaf, module.to_string());
        }
    }
    exports
}

/// The names a use tree brings in: `a::{b, c as d}` gives `b` and `d`.
fn leaves(tree: &str) -> Vec<String> {
    let tree = tree.trim();
    if let Some(inner) = tree.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
        return split_top(inner)
            .iter()
            .flat_map(|part| leaves(part))
            .collect();
    }
    if let Some((_, rest)) = tree.split_once("::") {
        return leaves(rest);
    }
    let name = tree.rsplit(" as ").next().unwrap_or(tree).trim();
    if name.is_empty() || name == "*" || name == "self" {
        Vec::new()
    } else {
        vec![name.to_string()]
    }
}

fn split_top(list: &str) -> Vec<String> {
    let (mut parts, mut depth, mut current) = (Vec::new(), 0, String::new());
    for character in list.chars() {
        match character {
            '{' => depth += 1,
            '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(character);
    }
    parts.push(current);
    parts
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .collect()
}

/// Every `crate::` path outside test code, as (line, top-level module it names). A root
/// item `lib.rs` defines itself counts as "lib".
fn references(text: &str, roots: &HashMap<String, String>) -> Vec<(usize, String)> {
    let mut found = BTreeMap::new();
    let code = without_test_modules(text);
    let mut rest = code.as_str();
    let mut offset = 0;
    while let Some(at) = rest.find("crate::") {
        let start = offset + at;
        let before = code[..start].chars().next_back();
        let after = &code[start + "crate::".len()..];
        offset = start + "crate::".len();
        rest = &code[offset..];
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let line = code[..start].matches('\n').count() + 1;
        let firsts = if let Some(inner) = after.strip_prefix('{') {
            let end = matching_brace(inner);
            split_top(&inner[..end])
                .iter()
                .map(|part| first_segment(part))
                .collect()
        } else {
            vec![first_segment(after)]
        };
        for first in firsts {
            let module = if LAYERS.contains(&first.as_str()) {
                first
            } else {
                roots.get(&first).cloned().unwrap_or_else(|| "lib".into())
            };
            found.entry((line, module)).or_insert(());
        }
    }
    found.into_keys().collect()
}

fn first_segment(path: &str) -> String {
    path.trim()
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect()
}

fn matching_brace(text: &str) -> usize {
    let mut depth = 1;
    for (index, character) in text.char_indices() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return index;
                }
            }
            _ => {}
        }
    }
    text.len()
}

/// Blanks `#[cfg(test)] mod … { … }` bodies, keeping line numbers.
fn without_test_modules(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index].trim();
        let next = lines.get(index + 1).map(|line| line.trim()).unwrap_or("");
        if is_test_only(line) && next.contains("mod ") && next.ends_with('{') {
            let mut depth = 0;
            while let Some(line) = lines.get(index) {
                depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
                out.push('\n');
                index += 1;
                if depth <= 0 && line.contains('}') {
                    break;
                }
            }
            continue;
        }
        out.push_str(lines[index]);
        index += 1;
    }
    out
}

/// Blanks comments and string and character literals, keeping line numbers.
fn strip(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let blank = |out: &mut String, c: char| out.push(if c == '\n' { '\n' } else { ' ' });
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            while i < chars.len() {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    blank(&mut out, chars[i]);
                    i += 1;
                }
            }
        } else if c == 'r'
            && matches!(next, Some('"') | Some('#'))
            && !is_ident(chars.get(i.wrapping_sub(1)))
        {
            let hashes = chars[i + 1..].iter().take_while(|c| **c == '#').count();
            if chars.get(i + 1 + hashes) != Some(&'"') {
                out.push(c);
                i += 1;
                continue;
            }
            i += 2 + hashes;
            while i < chars.len() {
                if chars[i] == '"'
                    && chars[i + 1..]
                        .iter()
                        .take(hashes)
                        .filter(|c| **c == '#')
                        .count()
                        == hashes
                {
                    i += 1 + hashes;
                    break;
                }
                blank(&mut out, chars[i]);
                i += 1;
            }
        } else if c == '"' {
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' {
                    blank(&mut out, chars[i]);
                    i += 1;
                }
                if let Some(&c) = chars.get(i) {
                    blank(&mut out, c);
                }
                i += 1;
            }
            i += 1;
        } else if c == '\'' && is_char_literal(&chars[i..]) {
            i += 1;
            while i < chars.len() && chars[i] != '\'' {
                if chars[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

fn is_ident(c: Option<&char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() || *c == '_')
}

/// `'a'` and `'\n'` are characters; `'a` is a lifetime.
fn is_char_literal(rest: &[char]) -> bool {
    match rest.get(1) {
        Some('\\') => true,
        Some(_) => rest.get(2) == Some(&'\''),
        None => false,
    }
}
