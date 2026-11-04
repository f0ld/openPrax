-- Schema v4 (P2-09): autosaved drafts of unsaved entries, per user and patient.
-- Drafts are not part of the record: not audited, overwritten in place,
-- deleted when the entry is saved. Encrypted like everything else.

CREATE TABLE draft (
    user_id    TEXT NOT NULL REFERENCES user (id),
    patient_id TEXT NOT NULL REFERENCES patient (id),
    text       TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (user_id, patient_id)
) STRICT;
