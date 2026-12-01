-- ADR 0082: the Device's Teams and their runs, each one protobuf record. A Team's name is
-- unique on the Device; the Server keeps that rule, since a batch replacing two rows may
-- pass through a moment where they share one.
CREATE TABLE teams (
    id TEXT PRIMARY KEY,
    team BLOB NOT NULL
);
CREATE TABLE team_runs (
    id TEXT PRIMARY KEY,
    run BLOB NOT NULL
);
