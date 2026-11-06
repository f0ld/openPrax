-- Schema v7 (P2-19): deleting a record after its retention ended (spec 6.3,
-- REQ-DS-4).
--
-- Clinical rows stay append-only. The only way to remove them is the purge
-- in `purge.rs`: it inserts the patient into `purge_guard`, deletes inside the
-- same transaction and removes the guard row before committing, so a guard
-- row is never visible outside that transaction. The delete triggers below
-- refuse every delete that is not covered by a guard row.

CREATE TABLE purge_guard (
    patient_id TEXT PRIMARY KEY
) STRICT;

DROP TRIGGER patient_version_no_delete;
CREATE TRIGGER patient_version_no_delete BEFORE DELETE ON patient_version
WHEN NOT EXISTS (SELECT 1 FROM purge_guard WHERE patient_id = OLD.patient_id)
BEGIN SELECT RAISE(ABORT, 'patient_version is append-only'); END;

DROP TRIGGER entry_version_no_delete;
CREATE TRIGGER entry_version_no_delete BEFORE DELETE ON entry_version
WHEN NOT EXISTS (SELECT 1 FROM purge_guard g JOIN entry e ON e.patient_id = g.patient_id
                 WHERE e.id = OLD.entry_id)
BEGIN SELECT RAISE(ABORT, 'entry_version is append-only'); END;

DROP TRIGGER diagnosis_no_delete;
CREATE TRIGGER diagnosis_no_delete BEFORE DELETE ON diagnosis
WHEN NOT EXISTS (SELECT 1 FROM purge_guard g JOIN entry e ON e.patient_id = g.patient_id
                 WHERE e.id = OLD.entry_id)
BEGIN SELECT RAISE(ABORT, 'diagnosis is append-only'); END;

CREATE TRIGGER entry_no_delete BEFORE DELETE ON entry
WHEN NOT EXISTS (SELECT 1 FROM purge_guard WHERE patient_id = OLD.patient_id)
BEGIN SELECT RAISE(ABORT, 'entry is append-only'); END;

CREATE TRIGGER attachment_no_delete BEFORE DELETE ON attachment
WHEN NOT EXISTS (SELECT 1 FROM purge_guard WHERE patient_id = OLD.patient_id)
BEGIN SELECT RAISE(ABORT, 'attachment is append-only'); END;

-- The patient row is the tombstone: it is never deleted.
CREATE TRIGGER patient_no_delete BEFORE DELETE ON patient
BEGIN SELECT RAISE(ABORT, 'patient is append-only'); END;

-- Blobs are shared by content: one may go only during a purge and only when
-- no attachment refers to it any more.
DROP TRIGGER blob_no_delete;
CREATE TRIGGER blob_no_delete BEFORE DELETE ON blob
WHEN NOT EXISTS (SELECT 1 FROM purge_guard)
  OR EXISTS (SELECT 1 FROM attachment WHERE sha256 = OLD.sha256)
BEGIN SELECT RAISE(ABORT, 'blob is append-only'); END;

-- One row per deleted record: what is left after deletion (no personal data).
CREATE TABLE deletion_log (
    patient_id   TEXT PRIMARY KEY REFERENCES patient (id),
    patient_no   INTEGER NOT NULL,
    deleted_at   TEXT NOT NULL,
    deleted_by   TEXT NOT NULL REFERENCES user (id),
    retain_until TEXT NOT NULL
) STRICT;
CREATE TRIGGER deletion_log_no_update BEFORE UPDATE ON deletion_log
BEGIN SELECT RAISE(ABORT, 'deletion_log is append-only'); END;
CREATE TRIGGER deletion_log_no_delete BEFORE DELETE ON deletion_log
BEGIN SELECT RAISE(ABORT, 'deletion_log is append-only'); END;

-- Remove deleted text from the full-text index itself, not only mark it.
INSERT INTO entry_fts (entry_fts, rank) VALUES ('secure-delete', 1);
