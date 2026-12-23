CREATE TABLE conversations (
    id         TEXT PRIMARY KEY,
    title      TEXT NOT NULL DEFAULT '',
    created_at BIGINT NOT NULL,
    updated_at BIGINT NOT NULL
);

CREATE TABLE turns (
    id              TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    position        BIGINT NOT NULL,
    attempt         BIGINT NOT NULL,
    retry_of        TEXT REFERENCES turns(id) ON DELETE CASCADE,
    device          TEXT NOT NULL,
    status          TEXT NOT NULL,
    error           TEXT,
    usage           TEXT,
    created_at      BIGINT NOT NULL,
    finished_at     BIGINT,
    UNIQUE (conversation_id, position, attempt)
);

CREATE INDEX turns_by_status ON turns (status, conversation_id, position);
CREATE INDEX turns_by_retry ON turns (retry_of) WHERE retry_of IS NOT NULL;

-- A user message belongs to the first attempt at its position; retries share it.
CREATE TABLE messages (
    id              TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    turn_id         TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    position        BIGINT NOT NULL,
    role            TEXT NOT NULL CHECK (role IN ('user', 'assistant')),
    content         TEXT NOT NULL,
    complete        BOOLEAN NOT NULL,
    created_at      BIGINT NOT NULL,
    UNIQUE (turn_id, role)
);

CREATE INDEX messages_by_position ON messages (conversation_id, position);

-- TEXT rather than JSONB: the trace shows exactly what was sent, and JSONB
-- would reorder keys and refuse \u0000.
CREATE TABLE trace_steps (
    turn_id    TEXT NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    seq        BIGINT NOT NULL,
    elapsed_ms BIGINT NOT NULL,
    payload    TEXT NOT NULL,
    PRIMARY KEY (turn_id, seq)
);

CREATE TABLE devices (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    token_hash   TEXT NOT NULL UNIQUE,
    created_at   BIGINT NOT NULL,
    last_seen_at BIGINT,
    revoked_at   BIGINT
);
