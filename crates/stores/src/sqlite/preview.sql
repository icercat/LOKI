-- All persistent preview-only objects live in the attached profile. The TEMP
-- views exist solely on this connection, never in the stable database.
CREATE TABLE IF NOT EXISTS lab.q_turns (
    id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, position INTEGER NOT NULL,
    attempt INTEGER NOT NULL, retry_of TEXT, device TEXT NOT NULL, status TEXT NOT NULL,
    error TEXT, usage TEXT, created_at INTEGER NOT NULL, finished_at INTEGER
) STRICT;
CREATE TABLE IF NOT EXISTS lab.q_messages (
    id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL,
    turn_id TEXT NOT NULL REFERENCES q_turns(id) ON DELETE CASCADE,
    position INTEGER NOT NULL, role TEXT NOT NULL, content TEXT NOT NULL,
    complete INTEGER NOT NULL, created_at INTEGER NOT NULL, UNIQUE(turn_id, role)
) STRICT;
CREATE TABLE IF NOT EXISTS lab.q_steps (
    turn_id TEXT NOT NULL REFERENCES q_turns(id) ON DELETE CASCADE,
    seq INTEGER NOT NULL, elapsed_ms INTEGER NOT NULL, payload TEXT NOT NULL,
    PRIMARY KEY(turn_id, seq)
) STRICT;
CREATE TABLE IF NOT EXISTS lab.q_vectors (
    id TEXT PRIMARY KEY, embedder TEXT NOT NULL, vector BLOB NOT NULL
) STRICT;

-- Publication to main precedes cleanup. Discard duplicates after a power loss,
-- and don't resurrect a thread or retry target deleted by the other edition.
DELETE FROM lab.q_turns WHERE id IN (SELECT id FROM main.turns)
    OR conversation_id NOT IN (SELECT id FROM main.conversations)
    OR (retry_of IS NOT NULL AND retry_of NOT IN (SELECT id FROM main.turns));
DELETE FROM lab.q_vectors WHERE id NOT IN (SELECT id FROM main.memories);

-- Reserve visible positions after all stable turns (including those still
-- streaming). Two replies to the same thread may finish in either order.
CREATE TEMP VIEW turns AS
SELECT * FROM main.turns WHERE status IN ('completed','cancelled','failed')
UNION ALL
SELECT q.id, q.conversation_id,
    CASE WHEN q.retry_of IS NOT NULL THEN q.position ELSE
        (SELECT coalesce(max(t.position)+1,0) FROM main.turns t WHERE t.conversation_id=q.conversation_id)
        + (SELECT count(*) FROM lab.q_turns earlier WHERE earlier.conversation_id=q.conversation_id
           AND earlier.retry_of IS NULL AND earlier.rowid < q.rowid
           AND NOT EXISTS (SELECT 1 FROM main.turns t WHERE t.id=earlier.id)) END,
    CASE WHEN q.retry_of IS NULL THEN q.attempt ELSE
        (SELECT max(t.attempt)+1 FROM main.turns t WHERE t.conversation_id=q.conversation_id
         AND t.position=q.position) END,
    q.retry_of, q.device, q.status, q.error, q.usage, q.created_at, q.finished_at
FROM lab.q_turns q JOIN main.conversations c ON c.id=q.conversation_id
WHERE NOT EXISTS (SELECT 1 FROM main.turns t WHERE t.id=q.id);

CREATE TEMP VIEW messages AS
SELECT m.* FROM main.messages m JOIN main.turns t ON t.id=m.turn_id
WHERE t.status IN ('completed','cancelled','failed')
UNION ALL
SELECT m.id, m.conversation_id, m.turn_id, t.position, m.role, m.content, m.complete, m.created_at
FROM lab.q_messages m JOIN temp.turns t ON t.id=m.turn_id
WHERE NOT EXISTS (SELECT 1 FROM main.turns s WHERE s.id=m.turn_id);

CREATE TEMP VIEW trace_steps AS
SELECT s.* FROM main.trace_steps s JOIN main.turns t ON t.id=s.turn_id
WHERE t.status IN ('completed','cancelled','failed')
UNION ALL
SELECT s.* FROM lab.q_steps s WHERE NOT EXISTS (SELECT 1 FROM main.turns t WHERE t.id=s.turn_id);

CREATE TEMP TRIGGER stage_turn INSTEAD OF INSERT ON turns BEGIN
    INSERT INTO q_turns VALUES (NEW.id,NEW.conversation_id,NEW.position,NEW.attempt,
        NEW.retry_of,NEW.device,NEW.status,NEW.error,NEW.usage,NEW.created_at,NEW.finished_at);
END;
CREATE TEMP TRIGGER stage_progress INSTEAD OF UPDATE ON turns BEGIN
    UPDATE q_turns SET status=NEW.status,error=NEW.error,usage=NEW.usage,
        finished_at=NEW.finished_at WHERE id=NEW.id;
END;
CREATE TEMP TRIGGER stage_message INSTEAD OF INSERT ON messages BEGIN
    INSERT INTO q_messages VALUES (NEW.id,NEW.conversation_id,NEW.turn_id,NEW.position,
        NEW.role,NEW.content,NEW.complete,NEW.created_at)
    ON CONFLICT(turn_id,role) DO UPDATE SET content=excluded.content,complete=excluded.complete;
END;
CREATE TEMP TRIGGER stage_trace INSTEAD OF INSERT ON trace_steps BEGIN
    INSERT INTO q_steps VALUES (NEW.turn_id,NEW.seq,NEW.elapsed_ms,NEW.payload);
END;
