-- `turn_id` is set when a memory retells an exchange, and empty for something
-- Loki was asked to keep. `vector` holds little-endian 32-bit floats.
CREATE TABLE memories (
    id         TEXT PRIMARY KEY,
    text       TEXT NOT NULL,
    turn_id    TEXT UNIQUE REFERENCES turns(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    embedder   TEXT NOT NULL DEFAULT '',
    vector     BLOB
) STRICT;
