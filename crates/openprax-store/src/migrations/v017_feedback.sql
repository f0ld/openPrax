-- Schema v17: what the first practices asked for (feedback of 2026-12-31).

-- Two more kinds of entries, „Spontanbericht“ and „Überlegungen“. Only the
-- check of the column changes, nothing that is stored, so the text of the
-- schema is replaced (https://www.sqlite.org/lang_altertable.html, section 8)
-- instead of copying every entry into a new table. The table below makes other
-- connections read the schema again.
PRAGMA writable_schema = ON;
UPDATE sqlite_schema
SET sql = replace(sql, '''Notiz'', ''Brief''))', '''Notiz'', ''Brief'', ''Spontanbericht'', ''Ueberlegungen''))')
WHERE type = 'table' AND name = 'entry';
PRAGMA writable_schema = RESET;

-- Whether a patient has died, set by hand. The newest version counts; without
-- one the patient is alive.
CREATE TABLE patient_deceased (
    patient_id TEXT NOT NULL REFERENCES patient (id),
    version    INTEGER NOT NULL CHECK (version > 0),
    deceased   INTEGER NOT NULL CHECK (deceased IN (0, 1)),
    valid_from TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id),
    PRIMARY KEY (patient_id, version)
) STRICT;
CREATE TRIGGER patient_deceased_no_update BEFORE UPDATE ON patient_deceased
BEGIN SELECT RAISE(ABORT, 'patient_deceased is append-only'); END;
CREATE TRIGGER patient_deceased_no_delete BEFORE DELETE ON patient_deceased
WHEN NOT EXISTS (SELECT 1 FROM purge_guard WHERE patient_id = OLD.patient_id)
BEGIN SELECT RAISE(ABORT, 'patient_deceased is append-only'); END;

-- The list of patients shows and filters by status. `last_contact` was at
-- least the day the patient was created, so whoever came from another program
-- seemed to have been here on the day of the import. From now on it is the
-- last entry or service, and the day of creation only without either.
-- Appointments do not count: they are deleted soon and leave no trace.
ALTER TABLE patient_current ADD COLUMN deceased INTEGER NOT NULL DEFAULT 0 CHECK (deceased IN (0, 1));
UPDATE patient_current SET last_contact = coalesce(
    (SELECT max(at) FROM (
        SELECT max(created_at) AS at FROM entry WHERE patient_id = patient_current.patient_id
        UNION ALL
        SELECT max(v.day) FROM performed_service p
        JOIN performed_service_version v ON v.performed_id = p.id
        WHERE p.patient_id = patient_current.patient_id AND v.withdrawn = 0
          AND v.version = (SELECT max(version) FROM performed_service_version WHERE performed_id = p.id)
    )),
    (SELECT created_at FROM patient WHERE id = patient_current.patient_id)
);

-- Any number of imported lists of fees, each with a name. Reference data like
-- the ICD catalogue: one audit event per import, renaming and removal.
CREATE TABLE fee_list (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL CHECK (name <> ''),
    -- In lower case, so that no two lists look the same.
    name_key    TEXT NOT NULL UNIQUE,
    imported_at TEXT NOT NULL
) STRICT;
CREATE TABLE fee_list_item (
    list_id  TEXT NOT NULL REFERENCES fee_list (id),
    position INTEGER NOT NULL,
    number   TEXT NOT NULL,
    heading  TEXT NOT NULL,
    text     TEXT NOT NULL,
    note     TEXT NOT NULL,
    min_fee  INTEGER,
    max_fee  INTEGER,
    PRIMARY KEY (list_id, position)
) STRICT, WITHOUT ROWID;
-- The one list there could be until now.
INSERT INTO fee_list (id, name, name_key, imported_at)
SELECT lower(hex(randomblob(16))), 'Eigenes Verzeichnis', 'eigenes verzeichnis',
       coalesce((SELECT max(at) FROM audit_event WHERE tbl = 'fee_list_import'), '')
WHERE EXISTS (SELECT 1 FROM fee_item);
INSERT INTO fee_list_item (list_id, position, number, heading, text, note, min_fee, max_fee)
SELECT l.id, i.position, i.number, i.heading, i.text, i.note, i.min_fee, i.max_fee
FROM fee_item i CROSS JOIN fee_list l;
DROP TABLE fee_item;

-- A calendar at a provider (CalDAV) that openPrax writes the times of a
-- practitioner to, for the phone (REQ-CAL-19). The password has to be stored
-- in a readable form to sign in with it; the whole database is encrypted.
CREATE TABLE calendar_link (
    resource_id TEXT PRIMARY KEY REFERENCES calendar_resource (id),
    url         TEXT NOT NULL CHECK (url <> ''),
    title       TEXT NOT NULL,
    username    TEXT NOT NULL,
    password    TEXT NOT NULL,
    -- 1 = the name of the person instead of „Belegt“.
    with_names  INTEGER NOT NULL CHECK (with_names IN (0, 1)),
    updated_at  TEXT NOT NULL,
    author_id   TEXT NOT NULL REFERENCES user (id)
) STRICT;
