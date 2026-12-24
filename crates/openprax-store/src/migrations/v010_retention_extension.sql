-- Schema v10 (P3-30): keeping a single record longer than the law requires,
-- with a reason (legal review L-03).
--
-- Every decision is a row of its own, the newest one counts. An empty `until`
-- takes an extension back. `retention.retain_until` stays the one deadline
-- everything else looks at and already includes the extension.

CREATE TABLE retention_extension (
    id         TEXT PRIMARY KEY,
    patient_id TEXT NOT NULL REFERENCES patient (id),
    until      TEXT NOT NULL,
    reason     TEXT NOT NULL CHECK (reason <> ''),
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;
CREATE INDEX retention_extension_patient ON retention_extension (patient_id);

CREATE TRIGGER retention_extension_no_update BEFORE UPDATE ON retention_extension
BEGIN SELECT RAISE(ABORT, 'retention_extension is append-only'); END;
-- The reason is about a person, so it goes with the record.
CREATE TRIGGER retention_extension_no_delete BEFORE DELETE ON retention_extension
WHEN NOT EXISTS (SELECT 1 FROM purge_guard WHERE patient_id = OLD.patient_id)
BEGIN SELECT RAISE(ABORT, 'retention_extension is append-only'); END;
