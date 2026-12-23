CREATE TABLE conversations (
    id         TEXT PRIMARY KEY,
    title      TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE turns (
    id              TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    position        INTEGER NOT NULL,
    attempt         INTEGER NOT NULL,
    retry_of        TEXT REFERENCES turns(id) ON DELETE CASCADE,
    device          TEXT NOT NULL,
    status          TEXT NOT NULL,
    error           TEXT,
    usage           TEXT,
    created_at      INTEGER NOT NULL,
    finished_at     INTEGER,
    UNIQUE (conversation_id, position, attempt)
) STRICT;

CREATE INDEX turns_by_status ON turns (status, conversation_id, position);

-- A user message belongs to the first attempt at its position; retries share it.
CREATE TABLE messages (
    id              TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    turn_id         TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    position        INTEGER NOT NULL,
    role            TEXT NOT NULL CHECK (role IN ('user', 'assistant')),
    content         TEXT NOT NULL,
    complete        INTEGER NOT NULL,
    created_at      INTEGER NOT NULL,
    UNIQUE (turn_id, role)
) STRICT;

CREATE INDEX messages_by_position ON messages (conversation_id, position);

CREATE TABLE trace_steps (
    turn_id    TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    seq        INTEGER NOT NULL,
    elapsed_ms INTEGER NOT NULL,
    payload    TEXT NOT NULL,
    PRIMARY KEY (turn_id, seq)
) STRICT, WITHOUT ROWID;

CREATE TABLE devices (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    token_hash   TEXT NOT NULL UNIQUE,
    created_at   INTEGER NOT NULL,
    last_seen_at INTEGER,
    revoked_at   INTEGER
) STRICT;
