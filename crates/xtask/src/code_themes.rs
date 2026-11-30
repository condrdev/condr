//! `cargo xtask code-themes`: the Preview and Diff Panes' code themes that two-face does
//! not bundle, vendored at fixed upstream revisions as the .tmTheme files syntect loads
//! (ADR 0032). Tokyo Night ships tmThemes and is copied unchanged; GitHub's VS Code themes
//! and JetBrains' editor schemes are converted. Run after changing a revision or a mapping.

use crate::{Result, fetch};
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

const OUTPUT: &str = "crates/condr-gui/assets/code_themes";

/// Each upstream's repository and the revision taken from it.
const UPSTREAM: &[(&str, &str, &str)] = &[
    (
        "tokyonight",
        "https://github.com/folke/tokyonight.nvim",
        "cdc07ac78467a233fd62c493de29a17e0cf2b2b6",
    ),
    // Shiki's copy of primer/github-vscode-theme's released themes.
    (
        "github",
        "https://github.com/shikijs/textmate-grammars-themes",
        "37edd1b26f18838050661d912334aba0ca7f4931",
    ),
    (
        "jetbrains",
        "https://github.com/JetBrains/intellij-community",
        "be6fb1281d6d55af955e3db68af81b8a6f9a6d4c",
    ),
];

/// Which TextMate scopes each JetBrains attribute colours. TextMate picks the most
/// specific selector, so `constant` here does not override `constant.numeric`.
const JETBRAINS_SCOPES: &[(&str, &str)] = &[
    ("DEFAULT_LINE_COMMENT", "comment"),
    ("DEFAULT_BLOCK_COMMENT", "comment.block"),
    (
        "DEFAULT_DOC_COMMENT",
        "comment.block.documentation, comment.line.documentation",
    ),
    (
        "DEFAULT_KEYWORD",
        "keyword, storage, constant.language, variable.language, markup.heading, entity.name.section",
    ),
    ("DEFAULT_OPERATION_SIGN", "keyword.operator"),
    ("DEFAULT_STRING", "string, markup.raw"),
    ("DEFAULT_VALID_STRING_ESCAPE", "constant.character.escape"),
    ("DEFAULT_NUMBER", "constant.numeric"),
    (
        "DEFAULT_CONSTANT",
        "constant, variable.other.constant, entity.name.constant",
    ),
    ("DEFAULT_FUNCTION_DECLARATION", "entity.name.function"),
    (
        "DEFAULT_FUNCTION_CALL",
        "variable.function, support.function",
    ),
    (
        "DEFAULT_CLASS_NAME",
        "entity.name.type, entity.name.class, entity.name.struct, entity.name.enum, entity.other.inherited-class, support.type, support.class",
    ),
    (
        "DEFAULT_INTERFACE_NAME",
        "entity.name.interface, entity.name.trait",
    ),
    (
        "DEFAULT_INSTANCE_FIELD",
        "variable.other.member, variable.other.property, support.type.property-name",
    ),
    ("DEFAULT_PARAMETER", "variable.parameter"),
    (
        "DEFAULT_METADATA",
        "meta.annotation, storage.type.annotation, entity.name.function.decorator",
    ),
    (
        "DEFAULT_PREDEFINED_SYMBOL",
        "support.function.builtin, support.type.builtin",
    ),
    ("DEFAULT_TAG", "entity.name.tag"),
    ("DEFAULT_ATTRIBUTE", "entity.other.attribute-name"),
    ("DEFAULT_ENTITY", "constant.character.entity"),
    ("DEFAULT_LABEL", "entity.name.label"),
];

pub(crate) fn run(repository: &Path) -> Result {
    let files = [
        ("tokyonight", "extras/sublime/tokyonight_day.tmTheme"),
        ("tokyonight", "extras/sublime/tokyonight_night.tmTheme"),
        (
            "github",
            "packages/tm-themes/themes/github-light-default.json",
        ),
        (
            "github",
            "packages/tm-themes/themes/github-dark-default.json",
        ),
        (
            "jetbrains",
            "platform/platform-resources/src/DefaultColorSchemesManager.xml",
        ),
        (
            "jetbrains",
            "platform/platform-resources/src/themes/Light.xml",
        ),
    ];
    let requests: Vec<_> = files
        .iter()
        .map(|(source, path)| {
            let (_, url, revision) = UPSTREAM
                .iter()
                .find(|(name, ..)| name == source)
                .expect("each file names an upstream");
            let raw = url.replace("https://github.com/", "https://raw.githubusercontent.com/");
            (format!("{raw}/{revision}/{path}"), false)
        })
        .collect();
    let texts: Vec<String> = fetch::all(&requests)?.into_iter().flatten().collect();
    let [
        tokyo_day,
        tokyo_night,
        github_light,
        github_dark,
        jetbrains_defaults,
        jetbrains_light,
    ] = &texts[..]
    else {
        unreachable!("six required downloads");
    };
    let jetbrains = Schemes::parse(&[jetbrains_defaults, jetbrains_light]);
    let themes = [
        ("tokyo-night-day.tmTheme", tokyo_day.clone()),
        ("tokyo-night.tmTheme", tokyo_night.clone()),
        (
            "github-light.tmTheme",
            from_vs_code("GitHub Light", github_light)?,
        ),
        (
            "github-dark.tmTheme",
            from_vs_code("GitHub Dark", github_dark)?,
        ),
        (
            "jetbrains-light.tmTheme",
            jetbrains.theme("JetBrains Light", "IntelliJ Light"),
        ),
        (
            "jetbrains-darcula.tmTheme",
            jetbrains.theme("JetBrains Darcula", "Darcula"),
        ),
    ];
    let output = repository.join(OUTPUT);
    fs::create_dir_all(&output)?;
    for (file, contents) in &themes {
        fs::write(output.join(file), contents)?;
    }
    fs::write(output.join("NOTICE"), notice())?;
    println!("wrote {} themes to {}", themes.len(), output.display());
    Ok(())
}

/// A plist value: text, left out when absent or empty, or a dictionary, always written.
enum Plist {
    Text(Option<String>),
    Dict(Vec<(&'static str, Plist)>),
}

fn text(value: Option<&str>) -> Plist {
    Plist::Text(value.map(str::to_owned))
}

/// A tmTheme plist: the global settings first, then one dictionary per scope rule.
fn tm_theme(name: &str, global: Plist, rules: Vec<Plist>) -> String {
    let mut lines = vec![
        r#"<?xml version="1.0" encoding="UTF-8"?>"#.to_owned(),
        r#"<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">"#.to_owned(),
        r#"<plist version="1.0">"#.to_owned(),
        "<dict>".to_owned(),
        "\t<key>name</key>".to_owned(),
        format!("\t<string>{}</string>", escape(name)),
        "\t<key>settings</key>".to_owned(),
        "\t<array>".to_owned(),
    ];
    dict(&[("settings", global)], "\t\t", &mut lines);
    for rule in &rules {
        if let Plist::Dict(entries) = rule {
            dict(entries, "\t\t", &mut lines);
        }
    }
    lines.extend(["\t</array>", "</dict>", "</plist>", ""].map(str::to_owned));
    lines.join("\n")
}

fn dict(entries: &[(&str, Plist)], indent: &str, lines: &mut Vec<String>) {
    lines.push(format!("{indent}<dict>"));
    for (key, value) in entries {
        match value {
            Plist::Text(Some(text)) if !text.is_empty() => {
                lines.push(format!("{indent}\t<key>{key}</key>"));
                lines.push(format!("{indent}\t<string>{}</string>", escape(text)));
            }
            Plist::Text(_) => {}
            Plist::Dict(entries) => {
                lines.push(format!("{indent}\t<key>{key}</key>"));
                dict(entries, &format!("{indent}\t"), lines);
            }
        }
    }
    lines.push(format!("{indent}</dict>"));
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// What JavaScript counts as true, which decided the rules the Node script kept.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// A VS Code colour theme: its editor colours become the global settings, its
/// `tokenColors` the rules.
fn from_vs_code(name: &str, json: &str) -> Result<String> {
    let theme: Value = serde_json::from_str(json)?;
    let color = |key: &str| text(theme["colors"][key].as_str());
    let global = Plist::Dict(vec![
        ("background", color("editor.background")),
        ("foreground", color("editor.foreground")),
        ("caret", color("editorCursor.foreground")),
        ("lineHighlight", color("editor.lineHighlightBackground")),
        ("selection", color("editor.selectionBackground")),
        ("gutterForeground", color("editorLineNumber.foreground")),
    ]);
    let rules = theme["tokenColors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|rule| truthy(&rule["scope"]) && truthy(&rule["settings"]))
        .map(|rule| {
            let scope = match &rule["scope"] {
                Value::Array(scopes) => scopes
                    .iter()
                    .map(|scope| scope.as_str().unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join(", "),
                scope => scope.as_str().unwrap_or_default().to_owned(),
            };
            let setting = |key: &str| text(rule["settings"][key].as_str());
            Plist::Dict(vec![
                ("name", text(rule["name"].as_str())),
                ("scope", Plist::Text(Some(scope))),
                (
                    "settings",
                    Plist::Dict(vec![
                        ("foreground", setting("foreground")),
                        ("background", setting("background")),
                        ("fontStyle", setting("fontStyle")),
                    ]),
                ),
            ])
        })
        .collect();
    Ok(tm_theme(name, global, rules))
}

/// An element of a JetBrains scheme file, read as the Node script read it: tags by a
/// regular expression, comments dropped, attribute values as written.
struct Element {
    name: String,
    attributes: HashMap<String, String>,
    children: Vec<usize>,
}

/// The documents' elements; element 0 holds each document's top-level ones.
fn parse_xml(documents: &[&String]) -> Vec<Element> {
    let comment = Regex::new(r"(?s)<!--.*?-->").expect("a valid pattern");
    let tag = Regex::new(r#"<(/?)([A-Za-z0-9_:-]+)((?:\s+[A-Za-z0-9_:-]+="[^"]*")*)\s*(/?)>"#)
        .expect("a valid pattern");
    let attribute = Regex::new(r#"([A-Za-z0-9_:-]+)="([^"]*)""#).expect("a valid pattern");
    let mut elements = vec![Element {
        name: String::new(),
        attributes: HashMap::new(),
        children: Vec::new(),
    }];
    for document in documents {
        let mut open = vec![0];
        for tag in tag.captures_iter(&comment.replace_all(document, "")) {
            if !tag[1].is_empty() {
                open.pop();
                continue;
            }
            let attributes = attribute
                .captures_iter(&tag[3])
                .map(|pair| (pair[1].to_owned(), pair[2].to_owned()))
                .collect();
            let index = elements.len();
            elements.push(Element {
                name: tag[2].to_owned(),
                attributes,
                children: Vec::new(),
            });
            let parent = *open.last().expect("more closing tags than opening ones");
            elements[parent].children.push(index);
            if tag[4].is_empty() {
                open.push(index);
            }
        }
    }
    elements
}

struct Scheme {
    parent: Option<String>,
    colors: HashMap<String, String>,
    /// Each attribute's `<option>` element.
    attributes: HashMap<String, usize>,
}

/// JetBrains' editor schemes by name, each inheriting what it leaves out from its parent.
struct Schemes {
    elements: Vec<Element>,
    schemes: HashMap<String, Scheme>,
}

impl Schemes {
    fn parse(documents: &[&String]) -> Self {
        let elements = parse_xml(documents);
        let mut schemes = HashMap::new();
        for element in &elements {
            if element.name != "scheme" {
                continue;
            }
            let section = |name: &str| -> Vec<usize> {
                element
                    .children
                    .iter()
                    .find(|&&child| elements[child].name == name)
                    .map(|&child| elements[child].children.clone())
                    .unwrap_or_default()
            };
            let attribute = |index: usize, name: &str| {
                elements[index]
                    .attributes
                    .get(name)
                    .cloned()
                    .unwrap_or_default()
            };
            schemes.insert(
                attribute_of(element, "name"),
                Scheme {
                    parent: element.attributes.get("parent_scheme").cloned(),
                    colors: section("colors")
                        .into_iter()
                        .map(|option| (attribute(option, "name"), attribute(option, "value")))
                        .collect(),
                    attributes: section("attributes")
                        .into_iter()
                        .map(|option| (attribute(option, "name"), option))
                        .collect(),
                },
            );
        }
        Self { elements, schemes }
    }

    /// `scheme` and its ancestors, nearest first.
    fn chain<'a>(&'a self, scheme: &str) -> impl Iterator<Item = &'a Scheme> {
        std::iter::successors(self.schemes.get(scheme), |current| {
            self.schemes.get(current.parent.as_deref()?)
        })
    }

    /// The nearest scheme that sets `key` wins; an option with only `baseAttributes`
    /// takes that attribute's value, looked up from `scheme` again.
    fn attribute(&self, scheme: &str, key: &str) -> HashMap<String, String> {
        for current in self.chain(scheme) {
            let Some(&option) = current.attributes.get(key) else {
                continue;
            };
            let option = &self.elements[option];
            let value = option
                .children
                .iter()
                .map(|&child| &self.elements[child])
                .find(|child| child.name == "value");
            if value.is_none()
                && let Some(base) = option
                    .attributes
                    .get("baseAttributes")
                    .filter(|base| !base.is_empty())
            {
                return self.attribute(scheme, base);
            }
            return value
                .into_iter()
                .flat_map(|value| &value.children)
                .map(|&field| {
                    let field = &self.elements[field];
                    // A missing value is unset, as `undefined` was.
                    let value = field.attributes.get("value").cloned().unwrap_or_default();
                    (attribute_of(field, "name"), value)
                })
                .collect();
        }
        HashMap::new()
    }

    fn color(&self, scheme: &str, key: &str) -> Option<String> {
        self.chain(scheme)
            .find_map(|current| current.colors.get(key).filter(|value| !value.is_empty()))
            .map(|value| hex(value))
    }

    fn theme(&self, name: &str, scheme: &str) -> String {
        let text_attributes = self.attribute(scheme, "TEXT");
        let field = |attributes: &HashMap<String, String>, key: &str| {
            attributes
                .get(key)
                .filter(|value| !value.is_empty())
                .map(|value| hex(value))
        };
        let global = Plist::Dict(vec![
            (
                "background",
                Plist::Text(Some(
                    field(&text_attributes, "BACKGROUND").unwrap_or_else(|| "#ffffff".into()),
                )),
            ),
            (
                "foreground",
                Plist::Text(Some(
                    field(&text_attributes, "FOREGROUND").unwrap_or_else(|| "#000000".into()),
                )),
            ),
            ("caret", Plist::Text(self.color(scheme, "CARET_COLOR"))),
            (
                "lineHighlight",
                Plist::Text(self.color(scheme, "CARET_ROW_COLOR")),
            ),
            (
                "selection",
                Plist::Text(self.color(scheme, "SELECTION_BACKGROUND")),
            ),
            (
                "gutterForeground",
                Plist::Text(self.color(scheme, "LINE_NUMBERS_COLOR")),
            ),
        ]);
        let mut rules: Vec<Plist> = JETBRAINS_SCOPES
            .iter()
            .filter_map(|&(key, scope)| {
                let value = self.attribute(scheme, key);
                let settings = [
                    field(&value, "FOREGROUND"),
                    field(&value, "BACKGROUND"),
                    value
                        .get("FONT_TYPE")
                        .and_then(|font| font_style(font))
                        .map(str::to_owned),
                ];
                settings.iter().any(Option::is_some).then(|| {
                    let [foreground, background, font_style] = settings;
                    Plist::Dict(vec![
                        ("name", text(Some(key))),
                        ("scope", text(Some(scope))),
                        (
                            "settings",
                            Plist::Dict(vec![
                                ("foreground", Plist::Text(foreground)),
                                ("background", Plist::Text(background)),
                                ("fontStyle", Plist::Text(font_style)),
                            ]),
                        ),
                    ])
                })
            })
            .collect();
        // Diffs take the IDE's own file-status colours.
        for (scope, key) in [
            ("markup.inserted", "FILESTATUS_ADDED"),
            ("markup.deleted", "FILESTATUS_DELETED"),
            ("meta.diff.range, meta.diff.header", "FILESTATUS_MODIFIED"),
        ] {
            rules.push(Plist::Dict(vec![
                ("name", text(Some(key))),
                ("scope", text(Some(scope))),
                (
                    "settings",
                    Plist::Dict(vec![("foreground", Plist::Text(self.color(scheme, key)))]),
                ),
            ]));
        }
        tm_theme(name, global, rules)
    }
}

/// An element's attribute; missing, the text JavaScript makes of `undefined`.
fn attribute_of(element: &Element, name: &str) -> String {
    element
        .attributes
        .get(name)
        .cloned()
        .unwrap_or_else(|| "undefined".into())
}

/// JetBrains writes RGB without leading zeros: `33b3` is #0033b3.
fn hex(value: &str) -> String {
    format!("#{value:0>6}")
}

fn font_style(font_type: &str) -> Option<&'static str> {
    match font_type {
        "1" => Some("bold"),
        "2" => Some("italic"),
        "3" => Some("bold italic"),
        _ => None,
    }
}

fn notice() -> String {
    let revisions: Vec<_> = UPSTREAM
        .iter()
        .map(|(name, url, revision)| format!("  {name}: {url} at {revision}"))
        .collect();
    format!(
        "The code themes in this directory are generated by `cargo xtask code-themes`
from these upstream revisions:
{}

tokyo-night-day.tmTheme and tokyo-night.tmTheme are extras/sublime/tokyonight_day and
tokyonight_night from folke/tokyonight.nvim, unchanged. They are licensed under
Apache-2.0; the complete Apache License 2.0 is in the repository's LICENSE and the
bundled Settings > Licenses text.

github-light.tmTheme and github-dark.tmTheme are converted from the GitHub Light
Default and GitHub Dark Default themes of primer/github-vscode-theme, as Shiki
redistributes them. They are licensed under the MIT License:

MIT License

Copyright (c) 2020 Primer

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the \"Software\"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

jetbrains-light.tmTheme and jetbrains-darcula.tmTheme take their colours from the
IntelliJ Light and Darcula editor schemes of JetBrains/intellij-community
(platform/platform-resources/src/themes/Light.xml and DefaultColorSchemesManager.xml),
mapped onto TextMate scopes by `cargo xtask code-themes`. They are licensed under
Apache-2.0; the complete Apache License 2.0 is in the repository's LICENSE and the
bundled Settings > Licenses text. Upstream NOTICE:

This software includes code from IntelliJ IDEA
Copyright (C) JetBrains s.r.o.
https://www.jetbrains.com/idea/
",
        revisions.join("\n")
    )
}

#[cfg(test)]
mod tests {
    use super::{Schemes, from_vs_code, hex};

    #[test]
    fn jetbrains_colours_pad_to_six_digits() {
        assert_eq!(hex("33b3"), "#0033b3");
        assert_eq!(hex("ffffff"), "#ffffff");
    }

    #[test]
    fn a_scheme_inherits_and_follows_base_attributes() {
        let parent = r#"<scheme name="Base"><!-- <scheme name="Gone"/> -->
            <colors><option name="CARET_COLOR" value="0"/></colors>
            <attributes>
              <option name="DEFAULT_KEYWORD"><value><option name="FOREGROUND" value="33b3"/><option name="FONT_TYPE" value="1"/></value></option>
            </attributes></scheme>"#
            .to_owned();
        let child = r#"<scheme name="Child" parent_scheme="Base"><attributes>
              <option name="DEFAULT_LABEL" baseAttributes="DEFAULT_KEYWORD"/>
            </attributes></scheme>"#
            .to_owned();
        let schemes = Schemes::parse(&[&parent, &child]);
        assert!(!schemes.schemes.contains_key("Gone"));
        let label = schemes.attribute("Child", "DEFAULT_LABEL");
        assert_eq!(label.get("FOREGROUND").map(String::as_str), Some("33b3"));
        // "0" is set, unlike an empty value.
        assert_eq!(
            schemes.color("Child", "CARET_COLOR").as_deref(),
            Some("#000000")
        );
        let theme = schemes.theme("Test", "Child");
        assert!(theme.contains("<key>name</key>\n\t\t\t<string>DEFAULT_LABEL</string>"));
        // A diff rule with no colour still writes its empty settings.
        assert!(theme.contains("<key>settings</key>\n\t\t\t<dict>\n\t\t\t</dict>"));
    }

    #[test]
    fn a_vs_code_rule_needs_a_scope_and_settings() {
        let theme = from_vs_code(
            "T",
            r##"{"colors": {"editor.background": "#fff", "editor.foreground": ""},
                "tokenColors": [
                  {"settings": {"foreground": "#111"}},
                  {"name": "A & B", "scope": ["a", "b"], "settings": {"foreground": "#222", "fontStyle": ""}}
                ]}"##,
        )
        .unwrap();
        assert!(theme.contains("<string>#fff</string>"));
        assert!(!theme.contains("<key>foreground</key>\n\t\t\t\t<string></string>"));
        assert!(!theme.contains("#111"));
        assert!(theme.contains("<string>A &amp; B</string>"));
        assert!(theme.contains("<string>a, b</string>"));
        assert!(!theme.contains("fontStyle"));
    }
}
