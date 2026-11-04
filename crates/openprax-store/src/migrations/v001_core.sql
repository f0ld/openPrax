-- Schema v1 (P1-04): practice, users, audit chain, access log, retention rules.
-- All timestamps are UTC RFC 3339 strings. IDs are UUIDv7 strings.

CREATE TABLE practice (
    id               INTEGER PRIMARY KEY CHECK (id = 1),
    name             TEXT NOT NULL,
    owner            TEXT NOT NULL,
    address          TEXT NOT NULL DEFAULT '',
    tax_number       TEXT NOT NULL DEFAULT '',
    permit_authority TEXT NOT NULL DEFAULT '',
    logo             BLOB,
    updated_at       TEXT NOT NULL
) STRICT;

-- Passwords are not stored here: a user's password unwraps their key slot
-- (keyslots.json), which is the authentication (see ADR-002).
CREATE TABLE user (
    id           TEXT PRIMARY KEY,
    login        TEXT NOT NULL UNIQUE COLLATE NOCASE,
    display_name TEXT NOT NULL,
    role         TEXT NOT NULL CHECK (role IN ('Inhaber', 'Therapeut', 'Empfang', 'Abrechnung')),
    active       INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
    created_at   TEXT NOT NULL
) STRICT;

CREATE TABLE audit_event (
    seq          INTEGER PRIMARY KEY,
    at           TEXT NOT NULL,
    user_id      TEXT,
    tbl          TEXT NOT NULL,
    row_id       TEXT NOT NULL,
    op           TEXT NOT NULL CHECK (op IN ('insert', 'update', 'purge', 'system')),
    payload_hash BLOB NOT NULL CHECK (length(payload_hash) = 32),
    prev_hash    BLOB NOT NULL CHECK (length(prev_hash) = 32),
    hash         BLOB NOT NULL CHECK (length(hash) = 32)
) STRICT;
CREATE INDEX audit_event_row ON audit_event (tbl, row_id);

CREATE TABLE access_log (
    id         TEXT PRIMARY KEY,
    user_id    TEXT NOT NULL REFERENCES user (id),
    patient_id TEXT,
    action     TEXT NOT NULL,
    at         TEXT NOT NULL
) STRICT;
CREATE INDEX access_log_patient ON access_log (patient_id, at);

CREATE TABLE retention_rule (
    id          TEXT PRIMARY KEY,
    class       TEXT NOT NULL,
    years       INTEGER NOT NULL CHECK (years > 0),
    start       TEXT NOT NULL CHECK (start IN ('from_date', 'from_end_of_year')),
    valid_from  TEXT NOT NULL,
    legal_basis TEXT NOT NULL,
    created_at  TEXT NOT NULL
) STRICT;

-- Append-only tables (spec 6.2). Rows can never be changed or removed.
CREATE TRIGGER audit_event_no_update BEFORE UPDATE ON audit_event
BEGIN SELECT RAISE(ABORT, 'audit_event is append-only'); END;
CREATE TRIGGER audit_event_no_delete BEFORE DELETE ON audit_event
BEGIN SELECT RAISE(ABORT, 'audit_event is append-only'); END;
CREATE TRIGGER access_log_no_update BEFORE UPDATE ON access_log
BEGIN SELECT RAISE(ABORT, 'access_log is append-only'); END;
CREATE TRIGGER access_log_no_delete BEFORE DELETE ON access_log
BEGIN SELECT RAISE(ABORT, 'access_log is append-only'); END;
CREATE TRIGGER retention_rule_no_update BEFORE UPDATE ON retention_rule
BEGIN SELECT RAISE(ABORT, 'retention_rule is append-only'); END;
CREATE TRIGGER retention_rule_no_delete BEFORE DELETE ON retention_rule
BEGIN SELECT RAISE(ABORT, 'retention_rule is append-only'); END;
