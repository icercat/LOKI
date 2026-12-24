-- A memory that a dream merged into another one stays, out of sight, until the
-- merge is undone or its successor is forgotten.
ALTER TABLE memories ADD COLUMN replaced_by TEXT REFERENCES memories(id) ON DELETE CASCADE;

CREATE INDEX memories_by_successor ON memories (replaced_by);

CREATE TABLE dreams (
    id          TEXT PRIMARY KEY,
    created_at  INTEGER NOT NULL,
    -- Messages up to this moment have been gone through.
    heard_until INTEGER NOT NULL
) STRICT;

-- `memory_id` is the new memory, or the first of two that disagree; `other_id`
-- is the second of those. `turn_id` is where the user said it, so the quote in
-- `because` leaves with the conversation.
CREATE TABLE dream_changes (
    id        TEXT PRIMARY KEY,
    dream_id  TEXT NOT NULL REFERENCES dreams(id) ON DELETE CASCADE,
    kind      TEXT NOT NULL CHECK (kind IN ('added', 'merged', 'conflict')),
    memory_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    other_id  TEXT REFERENCES memories(id) ON DELETE CASCADE,
    turn_id   TEXT REFERENCES turns(id) ON DELETE CASCADE,
    because   TEXT NOT NULL
) STRICT;

-- What the user took apart, or said may stand side by side. `one_id` sorts first.
CREATE TABLE kept_apart (
    one_id   TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    other_id TEXT NOT NULL REFERENCES memories(id) ON DELETE CASCADE,
    PRIMARY KEY (one_id, other_id)
) STRICT;
