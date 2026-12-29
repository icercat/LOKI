CREATE TABLE knowledge (
    id         TEXT PRIMARY KEY,
    text       TEXT COLLATE "C" NOT NULL,
    source     TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    -- A long note can exceed the maximum size of a PostgreSQL btree entry.
    text_hash  BYTEA NOT NULL UNIQUE
);

-- Survives removal of the last note. Inserted in the same transaction as the notes.
CREATE TABLE knowledge_seeds (name TEXT PRIMARY KEY);
