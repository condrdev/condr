# Changed-File Trees Fold at Once and Locate a File in Files

Status: accepted 2026-12-17. Amended 2026-12-21: Changes' row names how many files it totals before the `+N −N`.

Changes (ADR 0017) and the files under a commit in Git History (ADR 0046) are directory trees whose folders fold one at a time. Git Graph's copy of the commit tree already has IDEA's Expand All and Collapse All (ADR 0079), so the same tree folded at once in one place and not in the other two. None of the three could say where a file sits in the Workspace: Reveal in Finder opens the platform's file manager, not Files, and only for a local Server.

## Decision

**Each changed-file tree has Locate in Files, Expand All and Collapse All, in that order, as IntelliJ's Project view has them.** They are xsmall ghost icon buttons, Lucide `locate`, `chevrons-up-down` and `chevrons-down-up`, at the end of a row above the tree:

- Git History: the "N changed files" row above the selected commit's files, which comes and goes with the selection.
- Git Graph: its commit column's header, beside the same count, where Expand All and Collapse All already were.
- Changes: a new row between the comparison row and the sections. The summed `+N −N` moves down from the end of the comparison row to the start of this one, after how many files it totals, as a pull request sums its diff, and the buttons sit at its end. The row is there only while there are changes; with none, it would total nothing and its buttons would act on nothing.

Expand All forgets every fold of that tree. Collapse All folds every directory it draws, a repository's node included (ADR 0073), so a Workspace above several repositories collapses to its repositories. In Changes the sections are not directories: Collapse All leaves each one as it was, so its top level stays in view, and Expand All also opens a folded section, or it would change nothing there.

**Locate in Files shows a file in Files.** The right sidebar opens on Files, every directory above the file unfolds as if clicked, and the file's row is drawn selected and scrolled into view once its directory's listing lands. The list moves only as far as it takes to show the row. The located row takes the place of the file the Preview Pane shows as Files' one selected row, until a row of Files is clicked or another file is located. Locating opens nothing: the Preview Pane and the Session stay as they were, which Show File already covers. It is this Client's own view, as the folds are, and is not remembered across runs.

The button acts on the tree's selected file: in Changes the one the Diff Pane shows, in Git History the one the Diff Pane shows of the selected commit, in Git Graph the row clicked. A file's right-click menu has it too, after Show File, for any row: in Changes and in the commit menu Git History and Git Graph share. Both are disabled for a file that Changes reports deleted or that the commit deleted. A file the commit changed and something later renamed or deleted unfolds as far as its directories still exist and selects nothing, without a toast; telling would mean waiting for every listing on the way to compare, for a case that seldom happens. Git Graph in a Tab window, which has no right sidebar, opens Files in the Workspace's right sidebar wherever that is drawn, without bringing that window to the Workspace.

**Considered and declined.**

- The buttons in the right sidebar's title bar, beside Refresh: on Windows the window's caption buttons sit above the sidebar and leave too little room.
- The buttons at the end of Changes' comparison row: a long base branch, how far it has diverged, and the total already fill that row at the sidebar's narrowest.
- The strip of view buttons along the window's edge: it switches views and shows while the sidebar is closed.
- Buttons shown only on hover over the tree: no one would find them.
- Locate that also opens the file in the Preview Pane, which changes the Session for every Client, and a flash in place of a selection, which is easy to miss.
- One button that toggles between expanding and collapsing, which says less than Git Graph's two.

## Left out

Locating a directory row, a keyboard shortcut, and the reverse, IntelliJ's Select Opened File, which would find the Preview Pane's file in Files from Files itself.

## Consequences

ADR 0046 moved the summed `+N −N` from the sidebar header to the end of Changes' comparison row; it moves once more, to the start of the new row. Expand All and Collapse All's text is shared by the three trees. `CONTEXT.md`'s Changes, Files, Git History and Git Graph entries and the website's Changes page change with this ADR.

Tests: a visual test with a real Server in which Changes' Collapse All folds a directory and Expand All unfolds it, Locate in Files does nothing until the Diff Pane shows a file, then opens Files with its directories unfolded and its row, below the fold of a long directory, scrolled into view, and a click in Files lets it go; Git History's visual test locates the commit's file it shows.
