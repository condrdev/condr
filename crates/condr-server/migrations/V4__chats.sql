-- ADR 0115: what a Chat needs across a restart and no agent CLI records. A row per open
-- Chat: its process, which a Server that crashed left behind, the Turn under way, and why
-- the last one failed.
CREATE TABLE chats (
    pane INTEGER PRIMARY KEY,
    pid INTEGER,
    started_at INTEGER,
    turn TEXT,
    turn_message BLOB,
    failure TEXT
);
-- Its messages: whole, a protobuf record, until they are delivered, afterwards only who
-- sent each. One that takes the place of another names that by its Entry, and the Turns the
-- conversation is cut between.
CREATE TABLE chat_messages (
    pane INTEGER NOT NULL,
    id BLOB NOT NULL,
    state TEXT NOT NULL,
    position INTEGER NOT NULL,
    queued_at INTEGER NOT NULL,
    sender BLOB NOT NULL,
    parts BLOB,
    replaces TEXT,
    last_turn TEXT,
    next_turn TEXT,
    PRIMARY KEY (pane, id)
) WITHOUT ROWID;
-- Who answered each of its Requests; never what the answer was.
CREATE TABLE chat_answers (
    pane INTEGER NOT NULL,
    request TEXT NOT NULL,
    sender BLOB NOT NULL,
    PRIMARY KEY (pane, request)
) WITHOUT ROWID;
