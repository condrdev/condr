-- ADR 0120: a Team works in a group chat, not in a run.
DROP TABLE team_runs;
-- A row per open group chat, a protobuf record: its copy of the Team, who opened it, what
-- each Member was given and what waits.
CREATE TABLE groups (
    pane INTEGER PRIMARY KEY,
    record BLOB NOT NULL
);
-- What was said and done in it, each a protobuf record.
CREATE TABLE group_entries (
    pane INTEGER NOT NULL,
    id INTEGER NOT NULL,
    entry BLOB NOT NULL,
    PRIMARY KEY (pane, id)
) WITHOUT ROWID;
