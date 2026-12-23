-- Schema v9 (P3-21): records taken over from another program.
--
-- `import_origin` ties every imported row to its key in the old program. That
-- marks it as imported, keeps its original date apart from the time of the
-- import, and lets a later import add only what is new.

CREATE TABLE import_run (
    id          TEXT PRIMARY KEY,
    source      TEXT NOT NULL,
    file_sha256 TEXT NOT NULL,
    imported_at TEXT NOT NULL,
    author_id   TEXT NOT NULL REFERENCES user (id)
) STRICT;

CREATE TABLE import_origin (
    id            TEXT PRIMARY KEY,
    run_id        TEXT NOT NULL REFERENCES import_run (id),
    source        TEXT NOT NULL,
    target        TEXT NOT NULL CHECK (target IN ('patient', 'entry', 'attachment')),
    source_key    TEXT NOT NULL,
    patient_id    TEXT NOT NULL REFERENCES patient (id),
    -- ID of the patient, entry or attachment here. Two patients of the old
    -- program may be one patient here (duplicates), so it is not unique.
    target_id     TEXT NOT NULL,
    -- When the old program says it was documented; empty if unknown.
    documented_at TEXT NOT NULL,
    UNIQUE (source, target, source_key)
) STRICT;
CREATE INDEX import_origin_patient ON import_origin (patient_id);
-- An entry or attachment has one origin. One index each, because SQLite uses a
-- partial index only where the query repeats its condition word for word.
CREATE UNIQUE INDEX import_origin_entry ON import_origin (target_id) WHERE target = 'entry';
CREATE UNIQUE INDEX import_origin_attachment ON import_origin (target_id) WHERE target = 'attachment';

CREATE TRIGGER import_run_no_update BEFORE UPDATE ON import_run
BEGIN SELECT RAISE(ABORT, 'import_run is append-only'); END;
CREATE TRIGGER import_run_no_delete BEFORE DELETE ON import_run
BEGIN SELECT RAISE(ABORT, 'import_run is append-only'); END;
CREATE TRIGGER import_origin_no_update BEFORE UPDATE ON import_origin
BEGIN SELECT RAISE(ABORT, 'import_origin is append-only'); END;
-- The key in the old program points to a person, so it goes with the record.
CREATE TRIGGER import_origin_no_delete BEFORE DELETE ON import_origin
WHEN NOT EXISTS (SELECT 1 FROM purge_guard WHERE patient_id = OLD.patient_id)
BEGIN SELECT RAISE(ABORT, 'import_origin is append-only'); END;
