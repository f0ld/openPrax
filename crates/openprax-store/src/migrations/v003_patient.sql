-- Schema v3 (P2-01): patients and the Karteikarte (spec 6.1).
-- Clinical facts are append-only: a change writes a new version row.
-- Composite keys are audited as "<id>:<version>".

CREATE TABLE patient (
    id         TEXT PRIMARY KEY,
    patient_no INTEGER NOT NULL UNIQUE CHECK (patient_no > 0),
    created_at TEXT NOT NULL
) STRICT;

CREATE TABLE patient_version (
    patient_id           TEXT NOT NULL REFERENCES patient (id),
    version              INTEGER NOT NULL CHECK (version > 0),
    surname              TEXT NOT NULL,
    given_names          TEXT NOT NULL,
    birth_date           TEXT NOT NULL,
    sex                  TEXT NOT NULL CHECK (sex IN ('', 'w', 'm', 'd', 'x')),
    street               TEXT NOT NULL,
    postcode             TEXT NOT NULL,
    city                 TEXT NOT NULL,
    country              TEXT NOT NULL,
    phone                TEXT NOT NULL,
    email                TEXT NOT NULL,
    insurance_kind       TEXT NOT NULL
        CHECK (insurance_kind IN ('privat', 'beihilfe', 'gkv_zusatz', 'selbstzahler', 'andere')),
    insurer              TEXT NOT NULL,
    billing_recipient_id TEXT REFERENCES patient (id),
    warnings             TEXT NOT NULL,
    notes                TEXT NOT NULL,
    valid_from           TEXT NOT NULL,
    author_id            TEXT NOT NULL REFERENCES user (id),
    reason               TEXT NOT NULL,
    PRIMARY KEY (patient_id, version)
) STRICT;

-- Search index over the current master data. Derived, rebuildable, not audited.
CREATE TABLE patient_current (
    patient_id   TEXT PRIMARY KEY REFERENCES patient (id),
    patient_no   INTEGER NOT NULL,
    surname_key  TEXT NOT NULL,
    given_key    TEXT NOT NULL,
    birth_date   TEXT NOT NULL,
    phone_digits TEXT NOT NULL,
    display_name TEXT NOT NULL,
    city         TEXT NOT NULL,
    last_contact TEXT NOT NULL,
    -- Surname without particles, given names, birth date (DIN 5007-2 list order).
    sort_key     TEXT NOT NULL,
    -- 1 while the record is blocked (Gesperrt) or purged; mirrors `retention`.
    hidden       INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX patient_current_no ON patient_current (patient_no);
CREATE INDEX patient_current_birth ON patient_current (birth_date);
CREATE INDEX patient_current_day_month ON patient_current (substr(birth_date, 6));
CREATE INDEX patient_current_contact ON patient_current (last_contact);
CREATE INDEX patient_current_sort ON patient_current (sort_key);

CREATE TABLE treatment_case (
    id         TEXT PRIMARY KEY,
    patient_id TEXT NOT NULL REFERENCES patient (id),
    title      TEXT NOT NULL,
    opened_at  TEXT NOT NULL,
    closed_at  TEXT
) STRICT;
CREATE INDEX treatment_case_patient ON treatment_case (patient_id);

CREATE TABLE entry (
    id         TEXT PRIMARY KEY,
    patient_id TEXT NOT NULL REFERENCES patient (id),
    case_id    TEXT REFERENCES treatment_case (id),
    kind       TEXT NOT NULL CHECK (kind IN ('Anamnese', 'Befund', 'Diagnose', 'Therapie', 'Verlauf',
        'Medikation', 'Aufklaerung', 'Einwilligung', 'Notiz', 'Brief')),
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;
CREATE INDEX entry_patient ON entry (patient_id, created_at);

CREATE TABLE entry_version (
    entry_id        TEXT NOT NULL REFERENCES entry (id),
    version         INTEGER NOT NULL CHECK (version > 0),
    body            TEXT NOT NULL,
    structured_json TEXT NOT NULL DEFAULT '{}',
    valid_from      TEXT NOT NULL,
    author_id       TEXT NOT NULL REFERENCES user (id),
    reason          TEXT NOT NULL,
    PRIMARY KEY (entry_id, version)
) STRICT;

CREATE TABLE diagnosis (
    entry_id    TEXT NOT NULL,
    version     INTEGER NOT NULL,
    position    INTEGER NOT NULL,
    icd_code    TEXT NOT NULL,
    icd_version TEXT NOT NULL,
    text        TEXT NOT NULL,
    certainty   TEXT NOT NULL CHECK (certainty IN ('', 'V', 'G', 'Z', 'A')),
    laterality  TEXT NOT NULL CHECK (laterality IN ('', 'R', 'L', 'B')),
    PRIMARY KEY (entry_id, version, position),
    FOREIGN KEY (entry_id, version) REFERENCES entry_version (entry_id, version)
) STRICT;

CREATE TABLE attachment (
    id          TEXT PRIMARY KEY,
    patient_id  TEXT NOT NULL REFERENCES patient (id),
    entry_id    TEXT REFERENCES entry (id),
    filename    TEXT NOT NULL,
    mime        TEXT NOT NULL,
    sha256      TEXT NOT NULL REFERENCES blob (sha256),
    size        INTEGER NOT NULL,
    imported_at TEXT NOT NULL,
    author_id   TEXT NOT NULL REFERENCES user (id)
) STRICT;
CREATE INDEX attachment_patient ON attachment (patient_id);

CREATE TABLE consent (
    id          TEXT PRIMARY KEY,
    patient_id  TEXT NOT NULL REFERENCES patient (id),
    kind        TEXT NOT NULL,
    granted_at  TEXT NOT NULL,
    revoked_at  TEXT,
    document_id TEXT REFERENCES attachment (id),
    author_id   TEXT NOT NULL REFERENCES user (id)
) STRICT;
CREATE INDEX consent_patient ON consent (patient_id);

CREATE TABLE snippet (
    id         TEXT PRIMARY KEY,
    shortcut   TEXT NOT NULL UNIQUE COLLATE NOCASE,
    text       TEXT NOT NULL,
    owner_id   TEXT REFERENCES user (id),
    updated_at TEXT NOT NULL
) STRICT;

CREATE TABLE retention (
    patient_id     TEXT PRIMARY KEY REFERENCES patient (id),
    treatment_end  TEXT,
    retain_until   TEXT,
    blocked        INTEGER NOT NULL DEFAULT 0 CHECK (blocked IN (0, 1)),
    blocked_reason TEXT NOT NULL DEFAULT '',
    deleted_at     TEXT
) STRICT;

-- Append-only tables (spec 6.2). The retention purge (P2-19) will use a
-- dedicated, logged path.
CREATE TRIGGER patient_no_update BEFORE UPDATE ON patient
BEGIN SELECT RAISE(ABORT, 'patient is append-only'); END;
CREATE TRIGGER patient_version_no_update BEFORE UPDATE ON patient_version
BEGIN SELECT RAISE(ABORT, 'patient_version is append-only'); END;
CREATE TRIGGER patient_version_no_delete BEFORE DELETE ON patient_version
BEGIN SELECT RAISE(ABORT, 'patient_version is append-only'); END;
CREATE TRIGGER entry_no_update BEFORE UPDATE ON entry
BEGIN SELECT RAISE(ABORT, 'entry is append-only'); END;
CREATE TRIGGER entry_version_no_update BEFORE UPDATE ON entry_version
BEGIN SELECT RAISE(ABORT, 'entry_version is append-only'); END;
CREATE TRIGGER entry_version_no_delete BEFORE DELETE ON entry_version
BEGIN SELECT RAISE(ABORT, 'entry_version is append-only'); END;
CREATE TRIGGER diagnosis_no_update BEFORE UPDATE ON diagnosis
BEGIN SELECT RAISE(ABORT, 'diagnosis is append-only'); END;
CREATE TRIGGER diagnosis_no_delete BEFORE DELETE ON diagnosis
BEGIN SELECT RAISE(ABORT, 'diagnosis is append-only'); END;
CREATE TRIGGER attachment_no_update BEFORE UPDATE ON attachment
BEGIN SELECT RAISE(ABORT, 'attachment is append-only'); END;

-- Prefix index over every word of the current surname and given names (P2-04).
-- `sort_key` and `hidden` are copied so name searches never touch other tables
-- until the final page of results.
CREATE TABLE patient_name_token (
    token      TEXT NOT NULL,
    patient_id TEXT NOT NULL REFERENCES patient (id),
    sort_key   TEXT NOT NULL,
    hidden     INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (token, patient_id)
) STRICT, WITHOUT ROWID;
