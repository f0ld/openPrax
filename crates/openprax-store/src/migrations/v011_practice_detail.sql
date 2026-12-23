-- Schema v11 (P3-22): what the practice's own documents need to know about it,
-- beyond the letterhead in `practice`. One row per answer, so a later version
-- can ask for more without a new column (and without changing the audited form
-- of existing rows). Unknown keys are ignored.

CREATE TABLE practice_detail (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;
