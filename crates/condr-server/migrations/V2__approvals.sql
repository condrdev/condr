-- ADR 0084: the repository commands the person approved, each kept by the SHA-256 of its
-- repository and its exact text, so a changed command asks again.
CREATE TABLE approvals (
    key TEXT PRIMARY KEY,
    approved_at INTEGER NOT NULL
);
