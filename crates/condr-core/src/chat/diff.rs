//! The diffs an agent CLI writes as text, as the hunks the Diff Pane draws.

use crate::{DiffHunk, DiffLine, DiffLineKind, GitDiffStat};

/// The hunks of one file's unified diff. Its headers, and anything else that is no hunk, are
/// passed over, so a text that is no diff has none.
pub fn parse_unified_diff(patch: &str) -> Vec<DiffHunk> {
    let mut hunks: Vec<DiffHunk> = Vec::new();
    // The next line's number on each side, and how many the hunk's header still promises.
    let (mut old, mut new, mut old_left, mut new_left) = (0, 0, 0, 0);
    for line in patch.lines() {
        if old_left == 0 && new_left == 0 {
            if let Some((old_range, new_range)) = hunk_header(line) {
                (old, old_left) = old_range;
                (new, new_left) = new_range;
                hunks.push(DiffHunk {
                    old_start: old,
                    old_lines: old_left,
                    new_start: new,
                    new_lines: new_left,
                    lines: Vec::new(),
                });
            }
            continue;
        }
        let Some(hunk) = hunks.last_mut() else {
            continue;
        };
        let (kind, text) = match line.split_at_checked(1) {
            Some(("+", text)) => (DiffLineKind::Added, text),
            Some(("-", text)) => (DiffLineKind::Removed, text),
            Some((" ", text)) => (DiffLineKind::Context, text),
            // Some tools leave the space off an empty line of context.
            None => (DiffLineKind::Context, ""),
            // `\ No newline at end of file`.
            Some(_) => continue,
        };
        let in_old = kind != DiffLineKind::Added;
        let in_new = kind != DiffLineKind::Removed;
        hunk.lines.push(DiffLine {
            kind,
            old_number: in_old.then_some(old),
            new_number: in_new.then_some(new),
            text: text.to_owned(),
        });
        if in_old {
            old = old.saturating_add(1);
            old_left = old_left.saturating_sub(1);
        }
        if in_new {
            new = new.saturating_add(1);
            new_left = new_left.saturating_sub(1);
        }
    }
    hunks
}

/// Each side's first line and line count, from `@@ -1,2 +3,4 @@`.
fn hunk_header(line: &str) -> Option<((u32, u32), (u32, u32))> {
    let (ranges, _) = line.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let range = |text: &str| -> Option<(u32, u32)> {
        match text.split_once(',') {
            Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
            None => Some((text.parse().ok()?, 1)),
        }
    };
    Some((range(old)?, range(new)?))
}

/// The lines `hunks` add and remove.
pub fn diff_stat(hunks: &[DiffHunk]) -> GitDiffStat {
    let mut stat = GitDiffStat::default();
    for line in hunks.iter().flat_map(|hunk| &hunk.lines) {
        match line.kind {
            DiffLineKind::Added => stat.added += 1,
            DiffLineKind::Removed => stat.deleted += 1,
            DiffLineKind::Context => {}
        }
    }
    stat
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unified_diff_reads_as_numbered_hunks() {
        let hunks = parse_unified_diff(
            "--- a/x\n+++ b/x\n@@ -3,3 +3,4 @@ fn main() {\n one\n-two\n+2\n+--- 3\n three\n\\ No newline at end of file\n@@ -9 +10 @@\n-nine\n+9\n",
        );
        assert_eq!(hunks.len(), 2);
        assert_eq!(
            hunks[0]
                .lines
                .iter()
                .map(|line| (line.old_number, line.new_number, line.text.as_str()))
                .collect::<Vec<_>>(),
            [
                (Some(3), Some(3), "one"),
                (Some(4), None, "two"),
                (None, Some(4), "2"),
                (None, Some(5), "--- 3"),
                (Some(5), Some(6), "three"),
            ]
        );
        assert_eq!((hunks[1].old_start, hunks[1].new_start), (9, 10));
        assert_eq!(
            diff_stat(&hunks),
            GitDiffStat {
                added: 3,
                deleted: 2
            }
        );
        assert!(parse_unified_diff("not a diff\n+at all").is_empty());
        // The same lines as two texts' own diff has them.
        #[cfg(feature = "runtime")]
        assert_eq!(
            crate::text_hunks("one\ntwo\n", "one\n2\n"),
            parse_unified_diff("@@ -1,2 +1,2 @@\n one\n-two\n+2\n")
        );
        // Numbers no file has do not overflow.
        parse_unified_diff("@@ -4294967295,2 +4294967295,2 @@\n a\n b");
    }
}
