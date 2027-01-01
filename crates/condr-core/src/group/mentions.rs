//! Who a text names with `@` (ADR 0120).

use crate::chat::MessagePart;
use std::ops::Range;

/// Words that mean every Member where no Member is called so.
const EVERYONE: [&str; 3] = ["all", "所有人", "全員"];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Mention {
    /// Where the `@` and the name are in the text, in bytes.
    pub range: Range<usize>,
    pub who: Named,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Named {
    Everyone,
    /// As the group has it.
    Member(String),
}

/// What of a message can name Members. A file or a folder in it may be called as one is.
pub fn named_in(parts: &[MessagePart]) -> String {
    let parts = parts.iter().map(|part| match part {
        MessagePart::Text(text) => text.as_str(),
        _ => "\u{fffc}",
    });
    parts.collect()
}

/// The Members `text` names, in the order it does. An `@` in code or in a quoted line names
/// nobody, nor does one in the middle of a word, an address or a package's path.
pub fn mentions<'a>(text: &str, names: impl IntoIterator<Item = &'a str> + Clone) -> Vec<Mention> {
    let mut found = Vec::new();
    let mut at = 0;
    let mut fence: Option<(char, usize)> = None;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        match fence {
            Some((mark, length)) => {
                let (with, rest) = run(line.trim_start(), mark);
                if with >= length && rest.trim().is_empty() {
                    fence = None;
                }
            }
            None => {
                let bare = after_markers(line);
                fence = opens(bare);
                if fence.is_none() && !bare.starts_with('>') {
                    in_line(line, start, &names, &mut found);
                }
            }
        }
    }
    found
}

/// How many of `mark` `text` begins with, and what comes after them.
fn run(text: &str, mark: char) -> (usize, &str) {
    let rest = text.trim_start_matches(mark);
    (text.len() - rest.len(), rest)
}

/// The fence a line begins, which one at least as long ends.
fn opens(line: &str) -> Option<(char, usize)> {
    ['`', '~'].into_iter().find_map(|mark| {
        let (length, info) = run(line, mark);
        // Backticks that come again in the line are code within it.
        (length >= 3 && !(mark == '`' && info.contains('`'))).then_some((mark, length))
    })
}

/// A line without the marks of the lists it is in.
fn after_markers(line: &str) -> &str {
    let mut line = line.trim_start();
    loop {
        let rest = line.strip_prefix(['-', '*', '+']).or_else(|| {
            let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
            (number.len() < line.len()).then(|| number.strip_prefix(['.', ')']))?
        });
        match rest.filter(|rest| rest.starts_with([' ', '\t'])) {
            Some(rest) => line = rest.trim_start(),
            None => return line,
        }
    }
}

fn in_line<'a>(
    line: &str,
    start: usize,
    names: &(impl IntoIterator<Item = &'a str> + Clone),
    found: &mut Vec<Mention>,
) {
    let mut code: Option<usize> = None;
    let mut before = None;
    let mut rest = line;
    while let Some(next) = rest.chars().next() {
        if next == '`' {
            let ticks = rest.len() - rest.trim_start_matches('`').len();
            code = match code {
                Some(open) if open == ticks => None,
                Some(open) => Some(open),
                // One that nothing closes is only a character.
                None => closes(&rest[ticks..], ticks).then_some(ticks),
            };
            before = Some(next);
            rest = &rest[ticks..];
            continue;
        }
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if next == '@'
            && code.is_none()
            && !before.is_some_and(word)
            && let Some((length, who)) = name(&rest[1..], names)
        {
            let at = start + line.len() - rest.len();
            found.push(Mention {
                range: at..at + 1 + length,
                who,
            });
            before = None;
            rest = &rest[1 + length..];
            continue;
        }
        before = Some(next);
        rest = &rest[next.len_utf8()..];
    }
}

/// Whether `ticks` backticks, no more and no fewer, come in `rest`.
fn closes(rest: &str, ticks: usize) -> bool {
    let mut runs = rest.split(|c| c != '`');
    runs.any(|run| run.len() == ticks)
}

/// The name `text` begins with, and how long it is there.
fn name<'a>(
    text: &str,
    names: &(impl IntoIterator<Item = &'a str> + Clone),
) -> Option<(usize, Named)> {
    let end = text
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .unwrap_or(text.len());
    let word = text[..end].trim_end_matches('-');
    // `@dev/tools` is a package.
    let mut after = text[word.len()..].chars();
    let goes_on = match after.next() {
        Some('_') => true,
        Some('/' | '.') => after.next().is_some_and(|c| c.is_ascii_alphanumeric()),
        _ => false,
    };
    if !word.is_empty() && goes_on {
        return None;
    }
    let mut named = names.clone().into_iter();
    if let Some(member) = named.find(|name| name.eq_ignore_ascii_case(word)) {
        return Some((word.len(), Named::Member(member.to_owned())));
    }
    let everyone = EVERYONE.iter().find(|all| {
        if all.is_ascii() {
            all.eq_ignore_ascii_case(word)
        } else {
            text.starts_with(**all)
        }
    });
    everyone.map(|all| (all.len(), Named::Everyone))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(text: &str) -> Vec<String> {
        let found = mentions(text, ["lead", "dev", "dev-2", "review"]);
        let named = found.into_iter().map(|mention| {
            let at = &text[mention.range];
            match mention.who {
                Named::Everyone => "*".to_owned(),
                Named::Member(name) => {
                    assert!(at.eq_ignore_ascii_case(&format!("@{name}")), "{at}");
                    name
                }
            }
        });
        named.collect()
    }

    #[test]
    fn a_name_counts_wherever_it_stands_and_only_whole() {
        for (text, expected) in [
            ("@dev fix it", vec!["dev"]),
            ("改好了@dev看一下，@review也看", vec!["dev", "review"]),
            ("@dev-2, then @Dev.", vec!["dev-2", "dev"]),
            ("**@dev** (@review)", vec!["dev", "review"]),
            ("@dev/@review", vec!["dev", "review"]),
            ("@所有人 停一下", vec!["*"]),
            ("所有人@全員どうぞ", vec!["*"]),
            ("@ALL look", vec!["*"]),
            // None of these is a Member's name.
            ("@dev-3 @developer @dev_x @test", vec![]),
            ("me@dev.com", vec![]),
            ("npm i @dev/tools and @dev.local", vec![]),
            ("@ dev, @, @-", vec![]),
        ] {
            assert_eq!(named(text), expected, "{text}");
        }
    }

    #[test]
    fn code_and_quotes_name_nobody() {
        for (text, expected) in [
            ("`@dev` is ``a ` @dev`` name", vec![]),
            ("```\n@dev\n```\n@review", vec!["review"]),
            ("~~~sh\n@dev\n```\n@dev\n~~~", vec![]),
            ("> @dev said\n@review", vec!["review"]),
            ("- > @dev said", vec![]),
            ("1. ```sh\n   @dev\n   ```\n@review", vec!["review"]),
            (
                "```cargo test``` fails, @dev\n@review",
                vec!["dev", "review"],
            ),
            ("````\n```\n@dev\n```\n@dev\n````\n@review", vec!["review"]),
            ("```\n```sh\n@dev\n```\n@review", vec!["review"]),
            ("- **@dev** do it\n2) @review", vec!["dev", "review"]),
            // Nothing closes it.
            ("a ` and @dev", vec!["dev"]),
        ] {
            assert_eq!(named(text), expected, "{text}");
        }
        let folder = MessagePart::Reference {
            path: "dev".into(),
            folder: true,
        };
        let look = MessagePart::Text("@review look at ".into());
        assert_eq!(named(&named_in(&[look, folder])), ["review"]);
    }
}
