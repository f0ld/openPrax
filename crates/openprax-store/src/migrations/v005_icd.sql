-- Schema v5 (P2-12): ICD-10-GM catalogue imported from the practice's own
-- BfArM download (REQ-CAT-1). Reference data: not audited row by row; each
-- import writes one audit event with the hash of its content.

CREATE TABLE icd_code (
    version    TEXT NOT NULL,
    code       TEXT NOT NULL,
    title      TEXT NOT NULL,
    search_key TEXT NOT NULL,
    terminal   INTEGER NOT NULL CHECK (terminal IN (0, 1)),
    PRIMARY KEY (version, code)
) STRICT, WITHOUT ROWID;
