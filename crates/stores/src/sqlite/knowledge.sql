CREATE TABLE knowledge (
    id         TEXT PRIMARY KEY,
    text       TEXT NOT NULL UNIQUE CHECK (instr(text, char(0)) = 0),
    source     TEXT NOT NULL CHECK (instr(source, char(0)) = 0),
    created_at INTEGER NOT NULL
) STRICT;

-- Survives removal of the last note. Inserted in the same transaction as the notes.
CREATE TABLE knowledge_seeds (name TEXT PRIMARY KEY) STRICT;
