-- Schema v16 (P6-04): products, prescriptions and recommendations (spec 8.3,
-- ADR-013). Also holds the table for products sold (P6-15), because a released
-- migration does not change any more.

-- The practice's own list. Nothing in it says anything about a patient.
CREATE TABLE product (
    id         TEXT PRIMARY KEY,
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;

CREATE TABLE product_version (
    product_id   TEXT NOT NULL REFERENCES product (id),
    version      INTEGER NOT NULL CHECK (version > 0),
    name         TEXT NOT NULL CHECK (name <> ''),
    pzn          TEXT NOT NULL CHECK (pzn = '' OR (length(pzn) = 8 AND pzn NOT GLOB '*[^0-9]*')),
    maker        TEXT NOT NULL,
    form         TEXT NOT NULL,          -- "Tropfen", with the strength
    package      TEXT NOT NULL,          -- "50 ml"
    -- Set by the practice, never derived. 'rx' includes narcotics and cannabis.
    supply       TEXT NOT NULL CHECK (supply IN ('unknown', 'no_medicine', 'free', 'pharmacy', 'rx')),
    instructions TEXT NOT NULL,          -- usual intake text, copied unchanged
    price        INTEGER CHECK (price >= 0),   -- cents, gross; NULL = not sold
    vat          TEXT CHECK (vat IN ('standard', 'reduced')),
    active       INTEGER NOT NULL CHECK (active IN (0, 1)),
    valid_from   TEXT NOT NULL,
    author_id    TEXT NOT NULL REFERENCES user (id),
    PRIMARY KEY (product_id, version),
    CHECK ((price IS NULL) = (vat IS NULL)),
    CHECK (price IS NULL OR supply IN ('no_medicine', 'free'))   -- § 43 AMG
) STRICT;
CREATE INDEX product_version_pzn ON product_version (pzn) WHERE pzn <> '';

-- One per patient, changed freely and not audited, like invoice_draft.
CREATE TABLE prescription_draft (
    patient_id TEXT PRIMARY KEY REFERENCES patient (id),
    content    TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;

CREATE TABLE prescription (
    id         TEXT PRIMARY KEY,
    patient_id TEXT NOT NULL REFERENCES patient (id),
    kind       TEXT NOT NULL CHECK (kind IN ('prescription', 'recommendation')),
    issued_on  TEXT NOT NULL,
    paper      TEXT NOT NULL CHECK (paper IN ('a6', 'a5', 'a4')),
    note       TEXT NOT NULL,
    entry_id   TEXT NOT NULL UNIQUE REFERENCES entry (id),
    repeats_id TEXT REFERENCES prescription (id),
    content    TEXT NOT NULL,            -- everything that was printed, as JSON
    pdf_sha256 TEXT NOT NULL REFERENCES blob (sha256),
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)   -- the person who signs
) STRICT;
CREATE INDEX prescription_patient ON prescription (patient_id, issued_on);
CREATE INDEX prescription_pdf ON prescription (pdf_sha256);
CREATE INDEX prescription_repeats ON prescription (repeats_id) WHERE repeats_id IS NOT NULL;

CREATE TABLE prescription_item (
    prescription_id TEXT NOT NULL REFERENCES prescription (id),
    position        INTEGER NOT NULL CHECK (position > 0),
    product_id      TEXT,                -- NULL for free text and a Rezeptur
    product_version INTEGER,
    name            TEXT NOT NULL CHECK (name <> ''),
    pzn             TEXT NOT NULL,
    maker           TEXT NOT NULL,
    form            TEXT NOT NULL,
    package         TEXT NOT NULL,
    composition     TEXT NOT NULL,       -- Rezeptur only, else ''
    quantity        INTEGER CHECK (quantity BETWEEN 1 AND 99),   -- packs; NULL = left open
    instructions    TEXT NOT NULL,
    supply          TEXT NOT NULL CHECK (supply IN ('unknown', 'no_medicine', 'free', 'pharmacy', 'rx')),
    PRIMARY KEY (prescription_id, position),
    CHECK ((product_id IS NULL) = (product_version IS NULL)),
    FOREIGN KEY (product_id, product_version) REFERENCES product_version (product_id, version)
) STRICT;
CREATE INDEX prescription_item_product ON prescription_item (product_id) WHERE product_id IS NOT NULL;

CREATE TABLE prescription_withdrawal (
    prescription_id TEXT PRIMARY KEY REFERENCES prescription (id),
    reason          TEXT NOT NULL CHECK (reason <> ''),
    created_at      TEXT NOT NULL,
    author_id       TEXT NOT NULL REFERENCES user (id)
) STRICT;

-- Which product, and which batch, a performed service was. A table of its own:
-- a new column would change what the audit log knows about old services.
CREATE TABLE performed_product (
    performed_id    TEXT PRIMARY KEY REFERENCES performed_service (id),
    product_id      TEXT NOT NULL,
    product_version INTEGER NOT NULL,
    batch           TEXT NOT NULL,       -- '' when not noted
    created_at      TEXT NOT NULL,
    author_id       TEXT NOT NULL REFERENCES user (id),
    FOREIGN KEY (product_id, product_version) REFERENCES product_version (product_id, version)
) STRICT;
CREATE INDEX performed_product_product ON performed_product (product_id);
CREATE INDEX performed_product_batch ON performed_product (batch) WHERE batch <> '';

CREATE TRIGGER prescription_same_patient BEFORE INSERT ON prescription
WHEN NOT EXISTS (SELECT 1 FROM entry WHERE id = NEW.entry_id AND patient_id = NEW.patient_id)
  OR (NEW.repeats_id IS NOT NULL AND NOT EXISTS
      (SELECT 1 FROM prescription WHERE id = NEW.repeats_id AND patient_id = NEW.patient_id))
BEGIN SELECT RAISE(ABORT, 'prescription belongs to another patient'); END;

CREATE TRIGGER product_no_update BEFORE UPDATE ON product
BEGIN SELECT RAISE(ABORT, 'product is append-only'); END;
CREATE TRIGGER product_no_delete BEFORE DELETE ON product
BEGIN SELECT RAISE(ABORT, 'product is append-only'); END;
CREATE TRIGGER product_version_no_update BEFORE UPDATE ON product_version
BEGIN SELECT RAISE(ABORT, 'product_version is append-only'); END;
CREATE TRIGGER product_version_no_delete BEFORE DELETE ON product_version
BEGIN SELECT RAISE(ABORT, 'product_version is append-only'); END;
CREATE TRIGGER prescription_no_update BEFORE UPDATE ON prescription
BEGIN SELECT RAISE(ABORT, 'prescription is append-only'); END;
CREATE TRIGGER prescription_item_no_update BEFORE UPDATE ON prescription_item
BEGIN SELECT RAISE(ABORT, 'prescription_item is append-only'); END;
CREATE TRIGGER prescription_withdrawal_no_update BEFORE UPDATE ON prescription_withdrawal
BEGIN SELECT RAISE(ABORT, 'prescription_withdrawal is append-only'); END;
CREATE TRIGGER performed_product_no_update BEFORE UPDATE ON performed_product
BEGIN SELECT RAISE(ABORT, 'performed_product is append-only'); END;

-- Deleted only together with the record, after its retention (v7).
CREATE TRIGGER prescription_no_delete BEFORE DELETE ON prescription
WHEN NOT EXISTS (SELECT 1 FROM purge_guard WHERE patient_id = OLD.patient_id)
BEGIN SELECT RAISE(ABORT, 'prescription is append-only'); END;
CREATE TRIGGER prescription_item_no_delete BEFORE DELETE ON prescription_item
WHEN NOT EXISTS (SELECT 1 FROM purge_guard g JOIN prescription p ON p.patient_id = g.patient_id
                 WHERE p.id = OLD.prescription_id)
BEGIN SELECT RAISE(ABORT, 'prescription_item is append-only'); END;
CREATE TRIGGER prescription_withdrawal_no_delete BEFORE DELETE ON prescription_withdrawal
WHEN NOT EXISTS (SELECT 1 FROM purge_guard g JOIN prescription p ON p.patient_id = g.patient_id
                 WHERE p.id = OLD.prescription_id)
BEGIN SELECT RAISE(ABORT, 'prescription_withdrawal is append-only'); END;
CREATE TRIGGER performed_product_no_delete BEFORE DELETE ON performed_product
WHEN NOT EXISTS (SELECT 1 FROM purge_guard g JOIN performed_service p ON p.patient_id = g.patient_id
                 WHERE p.id = OLD.performed_id)
BEGIN SELECT RAISE(ABORT, 'performed_product is append-only'); END;

-- A file is also in use when it is the PDF of a sheet. Whoever adds a kind of
-- file later has to repeat all of these; a test looks for forgotten ones.
DROP TRIGGER blob_no_delete;
DROP VIEW blob_use;
CREATE VIEW blob_use AS
SELECT sha256 FROM attachment
UNION ALL SELECT pdf_sha256 FROM invoice
UNION ALL SELECT pdf_sha256 FROM dunning
UNION ALL SELECT pdf_sha256 FROM prescription;
CREATE TRIGGER blob_no_delete BEFORE DELETE ON blob
WHEN NOT EXISTS (SELECT 1 FROM purge_guard)
  OR EXISTS (SELECT 1 FROM blob_use WHERE sha256 = OLD.sha256)
BEGIN SELECT RAISE(ABORT, 'blob is append-only'); END;
-- Every file of a deleted record is looked up there, and a record can now have
-- hundreds of them.
CREATE INDEX attachment_blob ON attachment (sha256);
