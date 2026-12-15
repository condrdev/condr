//! `cargo xtask file-icons`: JetBrains' file icons and filename associations, vendored at a
//! fixed upstream revision. Native file types override the bundled TextMate associations.
//! PSI, content detection and project-root markers need an IDE's project model; Condr has
//! filesystem data.

use crate::{Result, fetch};
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

const REVISION: &str = "50461b71767a52e286026538af67b05552d75f6e";
const ASSETS: &str = "crates/condr-gui/assets/icons/jetbrains";
const GENERATED: &str = "crates/condr-gui/src/widgets/file_icons/generated.rs";

/// Each icon and its source, the New UI resource (expui) wherever the platform or a
/// plugin provides one.
const ICONS: &[(&str, &str)] = &[
    ("unknown", "platform/icons/src/expui/fileTypes/unknown"),
    ("folder", "platform/icons/src/expui/nodes/folder"),
    ("text", "platform/icons/src/expui/fileTypes/text"),
    ("archive", "platform/icons/src/expui/fileTypes/archive"),
    ("image", "platform/icons/src/expui/fileTypes/image"),
    ("java", "platform/icons/src/expui/fileTypes/java"),
    ("javaClass", "platform/icons/src/expui/fileTypes/javaClass"),
    ("c", "platform/icons/src/expui/fileTypes/c"),
    ("cpp", "platform/icons/src/expui/fileTypes/cpp"),
    ("csharp", "platform/icons/src/expui/fileTypes/Csharp"),
    ("css", "platform/icons/src/expui/fileTypes/css"),
    ("dockerfile", "platform/icons/src/expui/fileTypes/docker"),
    ("gitignore", "platform/icons/src/expui/fileTypes/gitignore"),
    (
        "editorconfig",
        "platform/icons/src/expui/fileTypes/editorConfig",
    ),
    ("html", "platform/icons/src/expui/fileTypes/html"),
    ("xhtml", "platform/icons/src/expui/fileTypes/xhtml"),
    (
        "javascript",
        "platform/icons/src/expui/fileTypes/javaScript",
    ),
    (
        "typescript",
        "platform/icons/src/expui/fileTypes/typeScript",
    ),
    ("json", "platform/icons/src/expui/fileTypes/json"),
    ("markdown", "platform/icons/src/expui/fileTypes/markdown"),
    (
        "properties",
        "platform/icons/src/expui/fileTypes/properties",
    ),
    // ShFileType uses AllIcons.Nodes.Console.
    ("shellscript", "platform/icons/src/expui/fileTypes/text"),
    ("sql", "platform/icons/src/expui/fileTypes/sql"),
    ("swift", "platform/icons/src/expui/fileTypes/swiftLang"),
    ("toml", "platform/icons/src/expui/fileTypes/toml"),
    ("xml", "platform/icons/src/expui/fileTypes/xml"),
    ("yaml", "platform/icons/src/expui/fileTypes/yaml"),
    ("diff", "platform/icons/src/expui/fileTypes/patch"),
    ("bat", "platform/icons/src/expui/fileTypes/microsoftWindows"),
    ("groovy", "platform/icons/src/expui/fileTypes/groovy"),
    ("perl", "platform/icons/src/expui/fileTypes/perl"),
    ("restructuredtext", "platform/icons/src/expui/fileTypes/rst"),
    ("go", "platform/icons/src/language/go"),
    ("rust", "platform/icons/src/language/rust"),
    ("ruby", "platform/icons/src/language/ruby"),
    ("php", "platform/icons/src/expui/language/php"),
    (
        "kotlin",
        "plugins/kotlin/base/resources/resources/org/jetbrains/kotlin/idea/icons/expui/kotlin",
    ),
    (
        "python",
        "python/python-parser/resources/icons/com/jetbrains/python/parser/expui/python",
    ),
];

/// TextMate language ids that take another language's icon.
const ALIASES: &[(&str, &str)] = &[
    ("javascriptreact", "javascript"),
    ("typescriptreact", "typescript"),
    ("jsonc", "json"),
    ("jsonl", "json"),
    ("c++", "cpp"),
];

const BUNDLES: &[&str] = &[
    "bat",
    "cpp",
    "csharp",
    "css",
    "diff",
    "docker",
    "go",
    "groovy",
    "html",
    "java",
    "javascript",
    "json",
    "kotlin",
    "markdown-basics",
    "perl",
    "php",
    "python",
    "restructuredtext",
    "ruby",
    "rust",
    "shellscript",
    "sql",
    "swift",
    "typescript-basics",
    "xml",
    "yaml",
];

/// The native file type registrations imported, rather than keeping another copy of
/// their names, and the icon each file type takes.
const REGISTRATIONS: &[(&str, &[(&str, &str)])] = &[
    (
        "platform/platform-impl/resources/intellij.platform.ide.impl.xml",
        &[("ARCHIVE", "archive"), ("PLAIN_TEXT", "text")],
    ),
    (
        "platform/vcs-impl/resources/META-INF/VcsExtensions.xml",
        &[("PATCH", "diff")],
    ),
    (
        "json/resources/intellij.json.xml",
        &[("JSON", "json"), ("JSON5", "json"), ("JSON-lines", "json")],
    ),
    (
        "xml/xml-psi-impl/resources/intellij.xml.psi.impl.xml",
        &[
            ("HTML", "html"),
            ("XHTML", "xhtml"),
            ("XML", "xml"),
            ("DTD", "xml"),
        ],
    ),
    (
        "python/python-parser/resources/intellij.python.parser.xml",
        &[("Python", "python"), ("PythonStub", "python")],
    ),
    (
        "plugins/toml/core/src/main/resources/intellij.toml.core.xml",
        &[("TOML", "toml")],
    ),
    (
        "plugins/markdown/core/resources/META-INF/plugin.xml",
        &[("Markdown", "markdown")],
    ),
    (
        "plugins/sh/core/resources/intellij.sh.core.xml",
        &[("Shell Script", "shellscript")],
    ),
    (
        "plugins/yaml/resources/intellij.yaml.xml",
        &[("YAML", "yaml")],
    ),
    (
        "plugins/properties/properties-common/resources/intellij.properties.xml",
        &[("Properties", "properties")],
    ),
    (
        "plugins/editorconfig/common/resources/intellij.editorconfig.common.xml",
        &[("EditorConfig", "editorconfig")],
    ),
    (
        "plugins/git4idea/backend/resources/intellij.vcs.git.backend.xml",
        &[("GitIgnore file", "gitignore")],
    ),
];

/// What each file name, extension and pattern shows; a later source overrides.
#[derive(Default)]
struct Associations {
    names: BTreeMap<String, String>,
    names_insensitive: BTreeMap<String, String>,
    extensions: BTreeMap<String, String>,
    patterns: BTreeMap<String, String>,
}

fn upstream(path: &str) -> String {
    format!("https://raw.githubusercontent.com/JetBrains/intellij-community/{REVISION}/{path}")
}

pub(crate) fn run(repository: &Path) -> Result {
    let mut associations = Associations::default();
    let bundles: Vec<_> = BUNDLES
        .iter()
        .map(|bundle| {
            (
                upstream(&format!(
                    "plugins/textmate/lib/bundles/{bundle}/package.json"
                )),
                false,
            )
        })
        .collect();
    for (bundle, json) in BUNDLES.iter().zip(fetch::all(&bundles)?) {
        let json = json.expect("a bundle is required");
        associations
            .add_bundle(&json)
            .map_err(|error| format!("{bundle}: {error}"))?;
    }
    let registrations: Vec<_> = REGISTRATIONS
        .iter()
        .map(|(path, _)| (upstream(path), false))
        .collect();
    for ((_, types), xml) in REGISTRATIONS.iter().zip(fetch::all(&registrations)?) {
        associations.add_registrations(&xml.expect("a registration is required"), types);
    }
    associations
        .extensions
        .insert("class".into(), "javaClass".into());
    for extension in [
        "png", "bmp", "gif", "ico", "jpg", "jpeg", "tif", "tiff", "webp", "svg",
    ] {
        associations
            .extensions
            .insert(extension.into(), "image".into());
    }
    // These upstream patterns need at most one '*'; fail if that assumption changes.
    for pattern in associations.patterns.keys() {
        if pattern.contains('?') || pattern.matches('*').count() != 1 {
            return Err(format!("unsupported filename pattern: {pattern}").into());
        }
    }

    // Every download finishes before the committed assets are replaced.
    let svgs: Vec<_> = ICONS
        .iter()
        .flat_map(|(_, path)| {
            [
                (upstream(&format!("{path}.svg")), false),
                (upstream(&format!("{path}_dark.svg")), true),
            ]
        })
        .collect();
    let mut svgs = fetch::all(&svgs)?.into_iter();
    let mut assets = BTreeMap::new();
    for (icon, _) in ICONS {
        let light = svgs.next().flatten().expect("a light icon is required");
        let dark = svgs.next().flatten().unwrap_or_else(|| light.clone());
        assets.insert(icon.to_string(), light);
        assets.insert(format!("{icon}_dark"), dark);
    }
    let directory = repository.join(ASSETS);
    fs::create_dir_all(&directory)?;
    for entry in fs::read_dir(&directory)? {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "svg") {
            fs::remove_file(path)?;
        }
    }
    for (icon, svg) in &assets {
        fs::write(directory.join(format!("{icon}.svg")), svg)?;
    }

    let generated = repository.join(GENERATED);
    fs::write(&generated, associations.rust(assets.keys()))?;
    let formatted = Command::new("rustfmt")
        .args(["--edition", "2024"])
        .arg(&generated)
        .status()
        .map_err(|error| format!("rustfmt: {error}"))?;
    if !formatted.success() {
        return Err("rustfmt failed".into());
    }
    let Associations {
        names,
        names_insensitive,
        extensions,
        patterns,
    } = &associations;
    println!(
        "{} SVGs, {} names, {} extensions, {} patterns ({REVISION})",
        assets.len(),
        names.len() + names_insensitive.len(),
        extensions.len(),
        patterns.len()
    );
    Ok(())
}

impl Associations {
    /// A TextMate bundle's languages: their extensions, file names (lower-cased, as
    /// TextMateServiceImpl looks them up) and patterns that name no directory.
    fn add_bundle(&mut self, json: &str) -> Result {
        let bundle: Value = serde_json::from_str(json)?;
        let strings = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        };
        for language in bundle["contributes"]["languages"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let id = language["id"].as_str().unwrap_or_default();
            let icon = ALIASES
                .iter()
                .find(|(alias, _)| *alias == id)
                .map_or(id, |(_, icon)| icon);
            if !ICONS.iter().any(|(name, _)| *name == icon) {
                continue;
            }
            for extension in strings(&language["extensions"]) {
                let extension = extension.chars().skip(1).collect::<String>().to_lowercase();
                self.extensions.insert(extension, icon.into());
            }
            for name in strings(&language["filenames"]) {
                self.names_insensitive
                    .insert(name.to_lowercase(), icon.into());
            }
            for pattern in strings(&language["filenamePatterns"]) {
                if !pattern.contains('/') {
                    self.patterns.insert(pattern, icon.into());
                }
            }
        }
        Ok(())
    }

    /// The `<fileType>` declarations of a plugin's XML whose names `types` maps, read by
    /// pattern as the Node script did.
    fn add_registrations(&mut self, xml: &str, types: &[(&str, &str)]) {
        let declaration = Regex::new(r"<fileType\s+([^>]+)>").expect("a valid pattern");
        let attribute = Regex::new(r#"([A-Za-z0-9_]+)="([^"]*)""#).expect("a valid pattern");
        for declaration in declaration.captures_iter(xml) {
            let mut attributes = BTreeMap::new();
            for pair in attribute.captures_iter(&declaration[1]) {
                attributes.insert(pair[1].to_owned(), pair[2].to_owned());
            }
            let Some(&(_, icon)) = attributes
                .get("name")
                .and_then(|name| types.iter().find(|(file_type, _)| file_type == name))
            else {
                continue;
            };
            for (key, table, insensitive) in [
                ("extensions", &mut self.extensions, true),
                ("fileNames", &mut self.names, false),
                (
                    "fileNamesCaseInsensitive",
                    &mut self.names_insensitive,
                    true,
                ),
                ("patterns", &mut self.patterns, false),
            ] {
                for value in attributes
                    .get(key)
                    .into_iter()
                    .flat_map(|values| values.split(';'))
                {
                    let value = if insensitive {
                        value.to_lowercase()
                    } else {
                        value.to_owned()
                    };
                    table.insert(value, icon.into());
                }
            }
        }
    }

    /// The Rust tables file_icons.rs reads, before rustfmt.
    fn rust<'a>(&self, icons: impl Iterator<Item = &'a String>) -> String {
        let table = |name: &str, entries: Vec<(&String, &String)>| {
            let rows: Vec<_> = entries
                .iter()
                .map(|(key, icon)| format!("    ({}, {}),", quoted(key), quoted(icon)))
                .collect();
            format!(
                "pub(super) static {name}: &[(&str, &str)] = &[\n{}\n];\n",
                rows.join("\n")
            )
        };
        // Longer patterns first, so the most specific one matches.
        let mut patterns: Vec<_> = self.patterns.iter().collect();
        patterns.sort_by(|(a, _), (b, _)| b.len().cmp(&a.len()).then(a.cmp(b)));
        let icons: Vec<_> = icons
            .map(|icon| {
                format!(
                    "    ({}, include_bytes!(\"../../../assets/icons/jetbrains/{icon}.svg\")),",
                    quoted(icon)
                )
            })
            .collect();
        format!(
            "// Generated by `cargo xtask file-icons` from JetBrains/intellij-community
// {REVISION}; do not edit by hand.
// Upstream Apache-2.0 and MIT notices: assets/icons/NOTICE-FILE-ICONS.

{}
{}
{}
{}
pub(super) static ICONS: &[(&str, &[u8])] = &[
{}
];
",
            table("FILE_NAMES", self.names.iter().collect()),
            table(
                "FILE_NAMES_INSENSITIVE",
                self.names_insensitive.iter().collect()
            ),
            table("FILE_EXTENSIONS", self.extensions.iter().collect()),
            table("FILE_PATTERNS", patterns),
            icons.join("\n")
        )
    }
}

fn quoted(text: &str) -> String {
    serde_json::to_string(text).expect("a string serializes")
}

#[cfg(test)]
mod tests {
    use super::Associations;

    #[test]
    fn registrations_split_every_list_and_skip_unmapped_types() {
        let mut associations = Associations::default();
        associations.add_registrations(
            r#"<fileType name="JSON" extensions="json;JSONC;" fileNames=".babelrc"/>
               <fileType name="Other" extensions="zzz"/>
               <!-- <fileType name="JSON" extensions="commented"/> -->"#,
            &[("JSON", "json")],
        );
        let extensions: Vec<_> = associations.extensions.keys().map(String::as_str).collect();
        // A trailing ';' leaves an empty entry, as JavaScript's split did; a commented
        // declaration counts, as the pattern read it.
        assert_eq!(extensions, ["", "commented", "json", "jsonc"]);
        assert_eq!(associations.names[".babelrc"], "json");
    }

    #[test]
    fn bundles_drop_the_dot_and_directory_patterns() {
        let mut associations = Associations::default();
        associations
            .add_bundle(
                r#"{"contributes": {"languages": [
                    {"id": "jsonc", "extensions": [".JSONC"], "filenames": ["Foo.JSON"],
                     "filenamePatterns": ["*.code-workspace", "**/.vscode/*.json"]},
                    {"id": "nope", "extensions": [".x"]}
                ]}}"#,
            )
            .unwrap();
        assert_eq!(associations.extensions["jsonc"], "json");
        assert_eq!(associations.names_insensitive["foo.json"], "json");
        assert_eq!(
            associations.patterns.keys().collect::<Vec<_>>(),
            ["*.code-workspace"]
        );
        assert!(!associations.extensions.contains_key("x"));
    }
}
