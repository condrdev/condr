//! The GUI's own messages live in `locales/*.yml`, one file per area, each key with its
//! text in every language side by side; `rust_i18n::t!` looks one up under the current
//! locale (ADR 0066). Kit's components translate their own strings under the same locale.

use gpui_kit::SharedString;

/// A message in the language shown and in English, so Settings' search finds a setting by
/// either (ADR 0108). `message!` makes one from its key; a name that is the same in every
/// language, or data, converts from its text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Message {
    pub(crate) shown: SharedString,
    pub(crate) english: SharedString,
}

impl From<SharedString> for Message {
    fn from(text: SharedString) -> Self {
        Self {
            shown: text.clone(),
            english: text,
        }
    }
}

impl From<&'static str> for Message {
    fn from(text: &'static str) -> Self {
        SharedString::from(text).into()
    }
}

/// `t!`, in English too.
macro_rules! message {
    ($key:expr $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::i18n::Message {
            shown: ::rust_i18n::t!($key $(, $name = $value)*).into(),
            english: ::rust_i18n::t!($key, locale = "en" $(, $name = $value)*).into(),
        }
    };
}
pub(crate) use message;

/// The languages the GUI speaks, as `[client] language` names them, each with its own name
/// for itself, so someone who cannot read the one shown finds theirs.
pub(crate) const LANGUAGES: [(&str, &str); 4] = [
    ("en", "English"),
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
    ("ja", "日本語"),
];

/// The language to show: `configured` when the GUI speaks it, otherwise the first of the
/// system's preferred languages it speaks, otherwise English.
pub(crate) fn resolve(
    configured: Option<&str>,
    preferred: impl IntoIterator<Item = String>,
) -> &'static str {
    configured
        .and_then(|configured| {
            LANGUAGES
                .into_iter()
                .map(|(language, _)| language)
                .find(|language| *language == configured)
        })
        .or_else(|| preferred.into_iter().find_map(|tag| spoken(&tag)))
        .unwrap_or("en")
}

/// Which of `LANGUAGES` a system locale (`zh-Hans-CN`, `zh_CN.UTF-8`) asks for. Hong Kong and
/// Macau read the one Traditional Chinese there is, Taiwan's.
fn spoken(tag: &str) -> Option<&'static str> {
    let tag = tag
        .split(['.', '@'])
        .next()?
        .to_ascii_lowercase()
        .replace('_', "-");
    let mut parts = tag.split('-');
    match parts.next()? {
        "en" => Some("en"),
        "ja" => Some("ja"),
        "zh" => {
            let parts = parts.collect::<Vec<_>>();
            let traditional = !parts.contains(&"hans")
                && parts
                    .iter()
                    .any(|part| matches!(*part, "hant" | "tw" | "hk" | "mo"));
            Some(if traditional { "zh-TW" } else { "zh-CN" })
        }
        _ => None,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    fn messages(locale: &str) -> Vec<(String, String)> {
        crate::_rust_i18n_backend()
            .messages_for_locale(locale)
            .unwrap_or_default()
            .into_iter()
            .map(|(key, text)| (key.into_owned(), text.into_owned()))
            .collect()
    }

    fn keys(locale: &str) -> BTreeSet<String> {
        messages(locale).into_iter().map(|(key, _)| key).collect()
    }

    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.split("%{")
            .skip(1)
            .filter_map(|rest| rest.split_once('}').map(|(name, _)| name))
            .collect()
    }

    /// Every `.rs` file under `src`, full-line comments left out so a doc comment that
    /// shows `t!` is not read as a call.
    pub(crate) fn source() -> String {
        fn walk(directory: &Path, out: &mut String) {
            let mut entries = std::fs::read_dir(directory)
                .expect("src is readable")
                .map(|entry| entry.expect("readable entry").path())
                .collect::<Vec<_>>();
            entries.sort();
            for path in entries {
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|extension| extension == "rs") {
                    let text = std::fs::read_to_string(&path).expect("source is UTF-8");
                    for line in text.lines() {
                        if !line.trim_start().starts_with("//") {
                            out.push_str(line);
                            out.push('\n');
                        }
                    }
                }
            }
        }
        let mut out = String::new();
        walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut out);
        out
    }

    /// The literal key of every `t!("…")` and `message!("…")` in `source`, wherever
    /// rustfmt broke the call.
    fn called_keys(source: &str) -> BTreeSet<&str> {
        ["t!(", "message!("]
            .into_iter()
            .flat_map(|call| source.match_indices(call))
            .filter(|(at, _)| {
                !source[..*at]
                    .chars()
                    .next_back()
                    .is_some_and(|before| before.is_alphanumeric() || before == '_')
            })
            .filter_map(|(at, call)| {
                let rest = source[at + call.len()..].trim_start().strip_prefix('"')?;
                rest.split_once('"').map(|(key, _)| key)
            })
            // Keys are `area.snake_case.parts`; anything else is not a call, as this
            // file's own `"t!("` is not.
            .filter(|key| {
                !key.is_empty()
                    && key.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.'
                    })
            })
            .collect()
    }

    #[test]
    fn resolve_prefers_the_setting_then_the_system() {
        let system = |tags: &[&str]| tags.iter().map(|tag| tag.to_string()).collect::<Vec<_>>();
        assert_eq!(super::resolve(Some("en"), system(&["zh-Hans-CN"])), "en");
        assert_eq!(super::resolve(Some("zh-CN"), system(&["en-US"])), "zh-CN");
        // An unknown setting is no setting.
        assert_eq!(super::resolve(Some("fr"), system(&["zh-Hans-CN"])), "zh-CN");
        assert_eq!(super::resolve(None, system(&["zh_CN.UTF-8"])), "zh-CN");
        assert_eq!(super::resolve(None, system(&["zh-SG"])), "zh-CN");
        assert_eq!(super::resolve(None, system(&["zh-Hans-HK"])), "zh-CN");
        assert_eq!(super::resolve(Some("ja"), system(&["en-US"])), "ja");
        assert_eq!(
            super::resolve(None, system(&["zh-Hant-TW", "en-US"])),
            "zh-TW"
        );
        assert_eq!(super::resolve(None, system(&["zh_TW.UTF-8"])), "zh-TW");
        assert_eq!(super::resolve(None, system(&["zh-HK"])), "zh-TW");
        assert_eq!(super::resolve(None, system(&["ja_JP.UTF-8"])), "ja");
        assert_eq!(
            super::resolve(None, system(&["ko-KR", "ja-JP", "zh-Hans"])),
            "ja"
        );
        assert_eq!(super::resolve(None, system(&["de-DE"])), "en");
        assert_eq!(super::resolve(None, system(&[])), "en");
    }

    #[test]
    fn every_message_is_in_every_language() {
        let backend = crate::_rust_i18n_backend();
        let locales = backend.available_locales();
        assert_eq!(
            locales
                .iter()
                .map(|locale| &**locale)
                .collect::<BTreeSet<_>>(),
            BTreeSet::from(super::LANGUAGES.map(|(language, _)| language)),
            "locales/*.yml holds exactly these languages"
        );
        let english = keys("en");
        for (language, _) in super::LANGUAGES {
            let own = keys(language);
            let missing = english.difference(&own).collect::<Vec<_>>();
            let no_english = own.difference(&english).collect::<Vec<_>>();
            assert!(missing.is_empty(), "no {language} text: {missing:#?}");
            assert!(no_english.is_empty(), "no en text: {no_english:#?}");
        }
    }

    #[test]
    fn translations_keep_every_placeholder() {
        let english = messages("en")
            .into_iter()
            .collect::<std::collections::HashMap<_, _>>();
        for (language, _) in super::LANGUAGES {
            let mismatched = messages(language)
                .into_iter()
                .filter(|(key, text)| {
                    english
                        .get(key)
                        .is_some_and(|english| placeholders(text) != placeholders(english))
                })
                .map(|(key, _)| key)
                .collect::<Vec<_>>();
            assert!(
                mismatched.is_empty(),
                "{language} placeholders differ: {mismatched:#?}"
            );
        }
    }

    #[test]
    fn source_and_messages_name_the_same_keys() {
        let source = source();
        let english = keys("en");
        let unknown = called_keys(&source)
            .into_iter()
            .filter(|key| !english.contains(*key))
            .collect::<Vec<_>>();
        assert!(
            unknown.is_empty(),
            "t! names a key no locale file has: {unknown:#?}"
        );
        // A key taken from a table rather than a `t!` literal still appears quoted.
        let unused = english
            .iter()
            .filter(|key| !source.contains(&format!("\"{key}\"")))
            .collect::<Vec<_>>();
        assert!(unused.is_empty(), "no code names these keys: {unused:#?}");
    }

    #[test]
    fn called_keys_reads_split_calls_and_skips_other_macros() {
        let source = "t!(\"a.b\")\nassert!(\"x\")\nlet x = t!(\n    \"c.d\",\n    n = 1\n);\nmessage!(\"e.f\")";
        assert_eq!(called_keys(source), BTreeSet::from(["a.b", "c.d", "e.f"]));
    }
}
