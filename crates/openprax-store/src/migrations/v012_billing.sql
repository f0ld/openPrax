-- Schema v12 (P4-04): billing (spec 8.1, ADR-011).
--
-- Everything that has left the practice (invoices, payments, reminders) is
-- append-only. What must never happen is refused here as well, not only in the
-- program: cash, skipped or repeated numbers, one service on two invoices.
-- Money is in cents, gross. Composite keys are audited as "<id>:<version>".

-- The practice's price list.
CREATE TABLE service (
    id         TEXT PRIMARY KEY,
    created_at TEXT NOT NULL
) STRICT;

CREATE TABLE service_version (
    service_id TEXT NOT NULL REFERENCES service (id),
    version    INTEGER NOT NULL CHECK (version > 0),
    number     TEXT NOT NULL,
    title      TEXT NOT NULL CHECK (title <> ''),
    fee        INTEGER NOT NULL CHECK (fee >= 0),
    vat        TEXT NOT NULL CHECK (vat IN ('healing', 'standard', 'reduced')),
    active     INTEGER NOT NULL CHECK (active IN (0, 1)),
    valid_from TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id),
    PRIMARY KEY (service_id, version)
) STRICT;

-- A list of fees the practice has imported to compare with (GebüH, REQ-CAT-2).
-- Reference data like the ICD catalogue: replaced as a whole, one audit event
-- per import.
CREATE TABLE fee_item (
    position INTEGER PRIMARY KEY,
    number   TEXT NOT NULL,
    heading  TEXT NOT NULL,
    text     TEXT NOT NULL,
    note     TEXT NOT NULL,
    min_fee  INTEGER,
    max_fee  INTEGER
) STRICT;

-- What was done for a patient on a day. `service_id` only says where the text
-- came from; number, text and fee are copied and stay as they were.
CREATE TABLE performed_service (
    id         TEXT PRIMARY KEY,
    patient_id TEXT NOT NULL REFERENCES patient (id),
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;
CREATE INDEX performed_service_patient ON performed_service (patient_id);

CREATE TABLE performed_service_version (
    performed_id TEXT NOT NULL REFERENCES performed_service (id),
    version      INTEGER NOT NULL CHECK (version > 0),
    day          TEXT NOT NULL,
    service_id   TEXT REFERENCES service (id),
    number       TEXT NOT NULL,
    title        TEXT NOT NULL CHECK (title <> ''),
    -- Charged like the service with this number, because it has none itself.
    by_analogy   INTEGER NOT NULL CHECK (by_analogy IN (0, 1)),
    quantity     INTEGER NOT NULL CHECK (quantity BETWEEN 1 AND 999),
    fee          INTEGER NOT NULL CHECK (fee >= 0),
    vat          TEXT NOT NULL CHECK (vat IN ('healing', 'standard', 'reduced')),
    withdrawn    INTEGER NOT NULL CHECK (withdrawn IN (0, 1)),
    valid_from   TEXT NOT NULL,
    author_id    TEXT NOT NULL REFERENCES user (id),
    PRIMARY KEY (performed_id, version)
) STRICT;

-- One unfinished invoice per patient. A working note like `draft`: not
-- audited, overwritten in place, deleted when the invoice is issued.
CREATE TABLE invoice_draft (
    patient_id TEXT PRIMARY KEY REFERENCES patient (id),
    content    TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;

-- Numbers go on from `first_no`: for practices that change over during the
-- year, after a restored backup that lacks invoices already sent, and after an
-- invoice that got a wrong date because the clock was wrong.
CREATE TABLE invoice_series (
    id         TEXT PRIMARY KEY,
    year       INTEGER NOT NULL,
    first_no   INTEGER NOT NULL CHECK (first_no > 0),
    -- The latest invoice at that time, '' if there was none.
    after_id   TEXT NOT NULL,
    reason     TEXT NOT NULL CHECK (reason <> ''),
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;
CREATE INDEX invoice_series_year ON invoice_series (year, first_no);

-- Invoices and their cancellations, one series per year.
CREATE TABLE invoice (
    id         TEXT PRIMARY KEY,
    patient_id TEXT NOT NULL REFERENCES patient (id),
    year       INTEGER NOT NULL,
    no         INTEGER NOT NULL CHECK (no > 0),
    kind       TEXT NOT NULL CHECK (kind IN ('invoice', 'cancellation')),
    cancels_id TEXT UNIQUE REFERENCES invoice (id),
    issued_on  TEXT NOT NULL CHECK (CAST(substr(issued_on, 1, 4) AS INTEGER) = year),
    due_on     TEXT NOT NULL CHECK (due_on >= issued_on),
    -- Name of the recipient, for lists. The address is in `content`.
    recipient  TEXT NOT NULL,
    net        INTEGER NOT NULL,
    tax        INTEGER NOT NULL,
    gross      INTEGER NOT NULL CHECK (gross = net + tax),
    -- Everything that was printed, as JSON.
    content    TEXT NOT NULL,
    pdf_sha256 TEXT NOT NULL REFERENCES blob (sha256),
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id),
    UNIQUE (year, no),
    CHECK ((kind = 'cancellation') = (cancels_id IS NOT NULL))
) STRICT;
CREATE INDEX invoice_patient ON invoice (patient_id);
CREATE INDEX invoice_pdf ON invoice (pdf_sha256);

CREATE TABLE invoice_line (
    invoice_id   TEXT NOT NULL REFERENCES invoice (id),
    position     INTEGER NOT NULL CHECK (position > 0),
    performed_id TEXT NOT NULL REFERENCES performed_service (id),
    day          TEXT NOT NULL,
    number       TEXT NOT NULL,
    title        TEXT NOT NULL,
    by_analogy   INTEGER NOT NULL CHECK (by_analogy IN (0, 1)),
    quantity     INTEGER NOT NULL CHECK (quantity > 0),
    -- Negative on a cancellation.
    fee          INTEGER NOT NULL,
    amount       INTEGER NOT NULL CHECK (amount = quantity * fee),
    vat          TEXT NOT NULL CHECK (vat IN ('healing', 'small_business', 'standard', 'reduced')),
    -- No tax on an exempt line (§ 14c UStG).
    vat_percent  INTEGER NOT NULL CHECK (vat_percent BETWEEN 0 AND 99),
    PRIMARY KEY (invoice_id, position),
    UNIQUE (invoice_id, performed_id),
    CHECK (vat IN ('standard', 'reduced') OR vat_percent = 0)
) STRICT;
CREATE INDEX invoice_line_performed ON invoice_line (performed_id);

-- Money that arrived, or went back if negative. There is no way to record
-- cash: a program that can is a cash register (§ 146a AO, REQ-KASSE-1).
CREATE TABLE payment (
    id          TEXT PRIMARY KEY,
    invoice_id  TEXT NOT NULL REFERENCES invoice (id),
    day         TEXT NOT NULL,
    amount      INTEGER NOT NULL CHECK (amount <> 0),
    way         TEXT NOT NULL CHECK (way IN ('transfer', 'card', 'direct_debit')),
    reference   TEXT NOT NULL,
    -- Entry of a bank statement, so that it is not booked twice; or empty.
    bank_key    TEXT NOT NULL,
    -- A mistake is undone by a second row with the opposite amount.
    reverses_id TEXT UNIQUE REFERENCES payment (id),
    created_at  TEXT NOT NULL,
    author_id   TEXT NOT NULL REFERENCES user (id)
) STRICT;
CREATE INDEX payment_invoice ON payment (invoice_id);
CREATE INDEX payment_bank_key ON payment (bank_key) WHERE bank_key <> '';

-- Whether an invoice is still pursued; the newest row counts. „settled“ says
-- only that openPrax need not wait any longer: no amount, day or way of
-- payment (REQ-KASSE-1).
CREATE TABLE invoice_closing (
    id         TEXT PRIMARY KEY,
    invoice_id TEXT NOT NULL REFERENCES invoice (id),
    kind       TEXT NOT NULL CHECK (kind IN ('settled', 'waived', 'reopened')),
    reason     TEXT NOT NULL,
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id),
    CHECK (kind = 'waived' OR reason = '')
) STRICT;
CREATE INDEX invoice_closing_invoice ON invoice_closing (invoice_id);

CREATE TABLE dunning (
    id         TEXT PRIMARY KEY,
    invoice_id TEXT NOT NULL REFERENCES invoice (id),
    level      INTEGER NOT NULL CHECK (level BETWEEN 1 AND 3),
    issued_on  TEXT NOT NULL,
    due_on     TEXT NOT NULL CHECK (due_on >= issued_on),
    fee        INTEGER NOT NULL CHECK (fee >= 0),
    interest   INTEGER NOT NULL CHECK (interest >= 0),
    content    TEXT NOT NULL,
    pdf_sha256 TEXT NOT NULL REFERENCES blob (sha256),
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;
CREATE INDEX dunning_invoice ON dunning (invoice_id);
CREATE INDEX dunning_pdf ON dunning (pdf_sha256);

-- --- Rules -----------------------------------------------------------------

-- Numbers follow each other without a gap (REQ-GOBD-2), except where
-- `invoice_series` says why.
CREATE TRIGGER invoice_number_follows BEFORE INSERT ON invoice
WHEN NEW.no <> max(
    coalesce((SELECT max(no) + 1 FROM invoice WHERE year = NEW.year), 1),
    coalesce((SELECT max(first_no) FROM invoice_series WHERE year = NEW.year), 1))
BEGIN SELECT RAISE(ABORT, 'invoice numbers have no gaps'); END;

-- A cancellation belongs to an invoice of the same patient, not to another
-- cancellation.
CREATE TRIGGER invoice_cancels_an_invoice BEFORE INSERT ON invoice
WHEN NEW.kind = 'cancellation' AND NOT EXISTS (
    SELECT 1 FROM invoice i WHERE i.id = NEW.cancels_id AND i.kind = 'invoice'
      AND i.patient_id = NEW.patient_id AND i.gross = -NEW.gross AND i.tax = -NEW.tax)
BEGIN SELECT RAISE(ABORT, 'a cancellation mirrors one invoice'); END;

CREATE TRIGGER invoice_series_never_back BEFORE INSERT ON invoice_series
WHEN NEW.first_no < max(
    coalesce((SELECT max(no) + 1 FROM invoice WHERE year = NEW.year), 1),
    coalesce((SELECT max(first_no) FROM invoice_series WHERE year = NEW.year), 1))
BEGIN SELECT RAISE(ABORT, 'invoice numbers are never used again'); END;

-- Services that are on an invoice which has not been cancelled.
CREATE VIEW billed_service AS
SELECT l.performed_id, i.id AS invoice_id, i.year, i.no
FROM invoice_line l JOIN invoice i ON i.id = l.invoice_id
WHERE i.kind = 'invoice' AND NOT EXISTS (SELECT 1 FROM invoice c WHERE c.cancels_id = i.id);

CREATE TRIGGER invoice_line_once BEFORE INSERT ON invoice_line
WHEN (SELECT kind FROM invoice WHERE id = NEW.invoice_id) = 'invoice'
  AND EXISTS (SELECT 1 FROM billed_service WHERE performed_id = NEW.performed_id)
BEGIN SELECT RAISE(ABORT, 'the service is already on an invoice'); END;

CREATE TRIGGER invoice_line_same_patient BEFORE INSERT ON invoice_line
WHEN (SELECT patient_id FROM invoice WHERE id = NEW.invoice_id)
  IS NOT (SELECT patient_id FROM performed_service WHERE id = NEW.performed_id)
BEGIN SELECT RAISE(ABORT, 'the service belongs to another patient'); END;

CREATE TRIGGER performed_service_version_locked BEFORE INSERT ON performed_service_version
WHEN EXISTS (SELECT 1 FROM billed_service WHERE performed_id = NEW.performed_id)
BEGIN SELECT RAISE(ABORT, 'the service is on an invoice'); END;

CREATE TRIGGER payment_for_an_invoice BEFORE INSERT ON payment
WHEN (SELECT kind FROM invoice WHERE id = NEW.invoice_id) IS NOT 'invoice'
BEGIN SELECT RAISE(ABORT, 'payments belong to an invoice'); END;

CREATE TRIGGER payment_reverses_the_same BEFORE INSERT ON payment
WHEN NEW.reverses_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM payment p WHERE p.id = NEW.reverses_id AND p.reverses_id IS NULL
      AND p.invoice_id = NEW.invoice_id AND p.amount = -NEW.amount AND p.way = NEW.way)
BEGIN SELECT RAISE(ABORT, 'a reversal mirrors one payment'); END;

-- --- Append-only -----------------------------------------------------------

CREATE TRIGGER service_no_update BEFORE UPDATE ON service
BEGIN SELECT RAISE(ABORT, 'service is append-only'); END;
CREATE TRIGGER service_no_delete BEFORE DELETE ON service
BEGIN SELECT RAISE(ABORT, 'service is append-only'); END;
CREATE TRIGGER service_version_no_update BEFORE UPDATE ON service_version
BEGIN SELECT RAISE(ABORT, 'service_version is append-only'); END;
CREATE TRIGGER service_version_no_delete BEFORE DELETE ON service_version
BEGIN SELECT RAISE(ABORT, 'service_version is append-only'); END;
CREATE TRIGGER invoice_series_no_update BEFORE UPDATE ON invoice_series
BEGIN SELECT RAISE(ABORT, 'invoice_series is append-only'); END;
CREATE TRIGGER invoice_series_no_delete BEFORE DELETE ON invoice_series
BEGIN SELECT RAISE(ABORT, 'invoice_series is append-only'); END;

CREATE TRIGGER performed_service_no_update BEFORE UPDATE ON performed_service
BEGIN SELECT RAISE(ABORT, 'performed_service is append-only'); END;
CREATE TRIGGER performed_service_version_no_update BEFORE UPDATE ON performed_service_version
BEGIN SELECT RAISE(ABORT, 'performed_service_version is append-only'); END;
CREATE TRIGGER invoice_no_update BEFORE UPDATE ON invoice
BEGIN SELECT RAISE(ABORT, 'invoice is append-only'); END;
CREATE TRIGGER invoice_line_no_update BEFORE UPDATE ON invoice_line
BEGIN SELECT RAISE(ABORT, 'invoice_line is append-only'); END;
CREATE TRIGGER payment_no_update BEFORE UPDATE ON payment
BEGIN SELECT RAISE(ABORT, 'payment is append-only'); END;
CREATE TRIGGER invoice_closing_no_update BEFORE UPDATE ON invoice_closing
BEGIN SELECT RAISE(ABORT, 'invoice_closing is append-only'); END;
CREATE TRIGGER dunning_no_update BEFORE UPDATE ON dunning
BEGIN SELECT RAISE(ABORT, 'dunning is append-only'); END;

-- Deleted only together with the record, after its retention (v7).
CREATE TRIGGER performed_service_no_delete BEFORE DELETE ON performed_service
WHEN NOT EXISTS (SELECT 1 FROM purge_guard WHERE patient_id = OLD.patient_id)
BEGIN SELECT RAISE(ABORT, 'performed_service is append-only'); END;
CREATE TRIGGER performed_service_version_no_delete BEFORE DELETE ON performed_service_version
WHEN NOT EXISTS (SELECT 1 FROM purge_guard g JOIN performed_service p ON p.patient_id = g.patient_id
                 WHERE p.id = OLD.performed_id)
BEGIN SELECT RAISE(ABORT, 'performed_service_version is append-only'); END;
CREATE TRIGGER invoice_no_delete BEFORE DELETE ON invoice
WHEN NOT EXISTS (SELECT 1 FROM purge_guard WHERE patient_id = OLD.patient_id)
BEGIN SELECT RAISE(ABORT, 'invoice is append-only'); END;
CREATE TRIGGER invoice_line_no_delete BEFORE DELETE ON invoice_line
WHEN NOT EXISTS (SELECT 1 FROM purge_guard g JOIN invoice i ON i.patient_id = g.patient_id
                 WHERE i.id = OLD.invoice_id)
BEGIN SELECT RAISE(ABORT, 'invoice_line is append-only'); END;
CREATE TRIGGER payment_no_delete BEFORE DELETE ON payment
WHEN NOT EXISTS (SELECT 1 FROM purge_guard g JOIN invoice i ON i.patient_id = g.patient_id
                 WHERE i.id = OLD.invoice_id)
BEGIN SELECT RAISE(ABORT, 'payment is append-only'); END;
CREATE TRIGGER invoice_closing_no_delete BEFORE DELETE ON invoice_closing
WHEN NOT EXISTS (SELECT 1 FROM purge_guard g JOIN invoice i ON i.patient_id = g.patient_id
                 WHERE i.id = OLD.invoice_id)
BEGIN SELECT RAISE(ABORT, 'invoice_closing is append-only'); END;
CREATE TRIGGER dunning_no_delete BEFORE DELETE ON dunning
WHEN NOT EXISTS (SELECT 1 FROM purge_guard g JOIN invoice i ON i.patient_id = g.patient_id
                 WHERE i.id = OLD.invoice_id)
BEGIN SELECT RAISE(ABORT, 'dunning is append-only'); END;

-- A file is also in use when it is the PDF of an invoice or a reminder.
CREATE VIEW blob_use AS
SELECT sha256 FROM attachment
UNION ALL SELECT pdf_sha256 FROM invoice
UNION ALL SELECT pdf_sha256 FROM dunning;

DROP TRIGGER blob_no_delete;
CREATE TRIGGER blob_no_delete BEFORE DELETE ON blob
WHEN NOT EXISTS (SELECT 1 FROM purge_guard)
  OR EXISTS (SELECT 1 FROM blob_use WHERE sha256 = OLD.sha256)
BEGIN SELECT RAISE(ABORT, 'blob is append-only'); END;
