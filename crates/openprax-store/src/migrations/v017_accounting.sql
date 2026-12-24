-- Schema v17 (P7-06): accounting for the Einnahmenüberschussrechnung (spec 8.4,
-- ADR-014). Holds the tables of the whole phase, because a released migration
-- does not change any more.
--
-- Receipts and bookings are append-only. There is no way of payment for cash
-- (REQ-KASSE-1). Money is in cents. Income from invoices is not repeated here:
-- it is read from `payment`. Codes that the law or a form may extend are free
-- text; the program checks them.

-- --- Receipts ----------------------------------------------------------------

CREATE TABLE receipt (
    id          TEXT PRIMARY KEY,
    -- Counts in the order of adding, without gaps (GoBD Rz. 68, 69).
    year        INTEGER NOT NULL,
    no          INTEGER NOT NULL CHECK (no > 0),
    kind        TEXT NOT NULL CHECK (kind <> ''),    -- 'scan', 'file', 'e_invoice', 'own'
    received_on TEXT NOT NULL CHECK (received_on IS date(received_on)),
    name        TEXT NOT NULL CHECK (name <> ''),
    mime        TEXT NOT NULL,
    sha256      TEXT NOT NULL UNIQUE REFERENCES blob (sha256),
    created_at  TEXT NOT NULL,
    author_id   TEXT NOT NULL REFERENCES user (id),
    UNIQUE (year, no)
) STRICT;

-- Put aside without a booking, or taken back; the newest row counts.
CREATE TABLE receipt_closing (
    id         TEXT PRIMARY KEY,
    receipt_id TEXT NOT NULL REFERENCES receipt (id),
    kind       TEXT NOT NULL CHECK (kind IN ('discarded', 'restored')),
    reason     TEXT NOT NULL,
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id),
    CHECK (kind = 'restored' OR reason <> '')
) STRICT;
CREATE INDEX receipt_closing_receipt ON receipt_closing (receipt_id);

-- --- Bookings ----------------------------------------------------------------

CREATE TABLE booking (
    id          TEXT PRIMARY KEY,
    -- The year it counts in; differs from `day` only by the ten-day rule.
    tax_year    INTEGER NOT NULL,
    no          INTEGER NOT NULL CHECK (no > 0),     -- per tax year, without gaps
    day         TEXT NOT NULL CHECK (day IS date(day)),
    -- Only for payments that recur (§ 11 EStG).
    due_on      TEXT CHECK (due_on IS date(due_on)),
    party       TEXT NOT NULL CHECK (party <> ''),
    text        TEXT NOT NULL,
    -- Positive: paid by the practice. Negative: received. The sum of the lines.
    gross       INTEGER NOT NULL CHECK (gross <> 0),
    way         TEXT NOT NULL CHECK (way IN ('transfer', 'card', 'direct_debit', 'private')),
    -- Entry of a bank statement: key, name and reference as the bank wrote them.
    bank_key    TEXT NOT NULL,
    bank_name   TEXT NOT NULL,
    reference   TEXT NOT NULL,
    -- A mistake is undone by a second booking with the opposite amounts.
    reverses_id TEXT UNIQUE REFERENCES booking (id),
    created_at  TEXT NOT NULL,
    author_id   TEXT NOT NULL REFERENCES user (id),
    UNIQUE (tax_year, no),
    CHECK (way <> 'private' OR bank_key = ''),
    CHECK (bank_key <> '' OR bank_name = ''),
    -- Paid and due from 22 December to 10 January. VAT by direct debit counts
    -- on the day it was due, whenever it is collected.
    CHECK (CASE tax_year - CAST(substr(day, 1, 4) AS INTEGER)
        WHEN 0 THEN 1
        WHEN -1 THEN coalesce(due_on BETWEEN tax_year || '-12-22' AND (tax_year + 1) || '-01-10', 0)
            AND (substr(day, 6) <= '01-10' OR (way = 'direct_debit' AND substr(day, 6) <= '01-31'))
        WHEN 1 THEN coalesce(due_on BETWEEN (tax_year - 1) || '-12-22' AND tax_year || '-01-10', 0)
            AND substr(day, 6) >= '12-22'
        ELSE 0 END)
) STRICT;
CREATE INDEX booking_day ON booking (tax_year, day);
CREATE INDEX booking_bank_key ON booking (bank_key) WHERE bank_key <> '';
-- Proposals from the last booking of the same payee.
CREATE INDEX booking_bank_name ON booking (bank_name) WHERE bank_name <> '';
CREATE INDEX booking_party ON booking (party COLLATE NOCASE);

CREATE TABLE booking_line (
    booking_id  TEXT NOT NULL REFERENCES booking (id),
    line        INTEGER NOT NULL CHECK (line > 0),
    category    TEXT NOT NULL CHECK (category <> ''),
    text        TEXT NOT NULL,
    pieces      INTEGER NOT NULL CHECK (pieces > 0),
    gross       INTEGER NOT NULL CHECK (gross <> 0),
    vat_percent INTEGER NOT NULL CHECK (vat_percent BETWEEN 0 AND 100),
    -- Tax contained in `gross`, as on the bill, and the part of it that gets a
    -- line of its own: input tax that is deducted, or VAT received.
    vat         INTEGER NOT NULL,
    vat_apart   INTEGER NOT NULL,
    -- Part of `gross` that is not business.
    private     INTEGER NOT NULL,
    -- Required details as JSON (participants, occasion, recipients, delivery).
    details     TEXT NOT NULL,
    PRIMARY KEY (booking_id, line),
    CHECK (abs(vat) <= abs(gross) AND (vat = 0 OR (vat > 0) = (gross > 0))),
    CHECK (abs(vat_apart) <= abs(vat) AND (vat_apart = 0 OR (vat_apart > 0) = (gross > 0))),
    CHECK (private = 0 OR (private > 0) = (gross > 0)),
    CHECK (abs(private) + abs(vat_apart) <= abs(gross))
) STRICT;

CREATE TABLE booking_receipt (
    booking_id TEXT NOT NULL REFERENCES booking (id),
    receipt_id TEXT NOT NULL REFERENCES receipt (id),
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id),
    PRIMARY KEY (booking_id, receipt_id)
) STRICT;
CREATE INDEX booking_receipt_receipt ON booking_receipt (receipt_id);

-- What is being typed. Changed freely and not audited, like invoice_draft; only
-- its author sees it.
CREATE TABLE booking_draft (
    id         TEXT PRIMARY KEY,
    receipt_id TEXT REFERENCES receipt (id),
    content    TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;
CREATE INDEX booking_draft_author ON booking_draft (author_id);
CREATE INDEX booking_draft_receipt ON booking_draft (receipt_id) WHERE receipt_id IS NOT NULL;

-- --- Assets ------------------------------------------------------------------

CREATE TABLE asset (
    id         TEXT PRIMARY KEY,
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id)
) STRICT;

CREATE TABLE asset_version (
    asset_id        TEXT NOT NULL REFERENCES asset (id),
    version         INTEGER NOT NULL CHECK (version > 0),
    name            TEXT NOT NULL CHECK (name <> ''),
    note            TEXT NOT NULL,
    kind            TEXT NOT NULL CHECK (kind <> ''),       -- group of the Anlage AVEÜR
    electric        INTEGER NOT NULL CHECK (electric IN (0, 1)),   -- car without emissions
    acquired_on     TEXT NOT NULL CHECK (acquired_on IS date(acquired_on)),
    cost            INTEGER NOT NULL CHECK (cost > 0),
    -- Price of all pieces without VAT: the limits for small assets (§ 6 Abs. 2,
    -- 2a EStG) are checked against it, also if the VAT is part of the cost.
    net             INTEGER NOT NULL CHECK (net BETWEEN 1 AND cost),
    pieces          INTEGER NOT NULL CHECK (pieces > 0),
    method          TEXT NOT NULL CHECK (method <> ''),
    months          INTEGER CHECK (months > 0),
    rate            INTEGER CHECK (rate > 0),               -- hundredths of a percent
    linear_from     INTEGER,                                -- year of the change to equal parts
    -- Taken over from earlier books: the state at the start of this year.
    opening_year    INTEGER,
    opening_value   INTEGER CHECK (opening_value >= 0),
    opening_special INTEGER CHECK (opening_special >= 0),
    -- Entered by mistake: does not count, with the reason.
    void            INTEGER NOT NULL CHECK (void IN (0, 1)),
    reason          TEXT NOT NULL,
    valid_from      TEXT NOT NULL,
    author_id       TEXT NOT NULL REFERENCES user (id),
    PRIMARY KEY (asset_id, version),
    CHECK ((opening_year IS NULL) = (opening_value IS NULL)),
    CHECK ((opening_year IS NULL) = (opening_special IS NULL)),
    CHECK (opening_year IS NULL OR opening_year > CAST(substr(acquired_on, 1, 4) AS INTEGER)),
    CHECK (void = 0 OR reason <> '')
) STRICT;

-- Which lines paid for an asset, or brought in the money for it. An asset can
-- be paid in several parts, and counts from its delivery in any case.
CREATE TABLE asset_booking (
    booking_id TEXT NOT NULL,
    line       INTEGER NOT NULL,
    asset_id   TEXT NOT NULL REFERENCES asset (id),
    kind       TEXT NOT NULL CHECK (kind IN ('purchase', 'sale')),
    created_at TEXT NOT NULL,
    author_id  TEXT NOT NULL REFERENCES user (id),
    PRIMARY KEY (booking_id, line),
    FOREIGN KEY (booking_id, line) REFERENCES booking_line (booking_id, line)
) STRICT;
CREATE INDEX asset_booking_asset ON asset_booking (asset_id);

-- Special depreciation of a year (§ 7g Abs. 5 EStG).
CREATE TABLE asset_extra (
    id          TEXT PRIMARY KEY,
    asset_id    TEXT NOT NULL REFERENCES asset (id),
    tax_year    INTEGER NOT NULL,
    kind        TEXT NOT NULL CHECK (kind <> ''),
    amount      INTEGER NOT NULL CHECK (amount <> 0),
    reverses_id TEXT UNIQUE REFERENCES asset_extra (id),
    created_at  TEXT NOT NULL,
    author_id   TEXT NOT NULL REFERENCES user (id)
) STRICT;
CREATE INDEX asset_extra_asset ON asset_extra (asset_id);

CREATE TABLE asset_disposal (
    id          TEXT PRIMARY KEY,
    asset_id    TEXT NOT NULL REFERENCES asset (id),
    day         TEXT NOT NULL CHECK (day IS date(day)),
    kind        TEXT NOT NULL CHECK (kind IN ('sold', 'scrapped', 'withdrawn')),
    -- What it was worth when the owner took it home.
    value       INTEGER CHECK (value >= 0),
    note        TEXT NOT NULL,
    reverses_id TEXT UNIQUE REFERENCES asset_disposal (id),
    created_at  TEXT NOT NULL,
    author_id   TEXT NOT NULL REFERENCES user (id),
    CHECK ((kind = 'withdrawn') = (value IS NOT NULL))
) STRICT;
CREATE INDEX asset_disposal_asset ON asset_disposal (asset_id);

-- --- Years -------------------------------------------------------------------

-- What the practice has answered for a year. NULL: not answered yet.
CREATE TABLE tax_year_version (
    tax_year     INTEGER NOT NULL,
    version      INTEGER NOT NULL CHECK (version > 0),
    vat_regime   TEXT CHECK (vat_regime IN ('small_business', 'regular')),
    input_tax    INTEGER CHECK (input_tax IN (0, 1)),       -- deducted at all
    small_assets TEXT CHECK (small_assets IN ('at_once', 'pool')),
    answers      TEXT NOT NULL,                             -- everything else, as JSON
    valid_from   TEXT NOT NULL,
    author_id    TEXT NOT NULL REFERENCES user (id),
    PRIMARY KEY (tax_year, version),
    CHECK (coalesce(vat_regime, '') <> 'small_business' OR coalesce(input_tax, 0) = 0)
) STRICT;

-- Flat rates and private shares of a year, with what they were computed from.
CREATE TABLE year_item (
    id          TEXT PRIMARY KEY,
    tax_year    INTEGER NOT NULL,
    kind        TEXT NOT NULL CHECK (kind <> ''),
    amount      INTEGER NOT NULL CHECK (amount <> 0),
    basis       TEXT NOT NULL,                              -- JSON
    reverses_id TEXT UNIQUE REFERENCES year_item (id),
    created_at  TEXT NOT NULL,
    author_id   TEXT NOT NULL REFERENCES user (id)
) STRICT;
CREATE INDEX year_item_year ON year_item (tax_year);

-- Until which day nothing changes any more (Festschreibung). The row with the
-- highest number counts; '' opens everything.
CREATE TABLE period_lock (
    no           INTEGER PRIMARY KEY,
    locked_until TEXT NOT NULL CHECK (locked_until = '' OR locked_until IS date(locked_until)),
    reason       TEXT NOT NULL,
    created_at   TEXT NOT NULL,
    author_id    TEXT NOT NULL REFERENCES user (id)
) STRICT;

CREATE VIEW locked_until AS
SELECT coalesce((SELECT locked_until FROM period_lock ORDER BY no DESC LIMIT 1), '') AS day;

-- Frozen figures of a year, the journal behind them and the sheet.
CREATE TABLE year_close (
    tax_year       INTEGER NOT NULL,
    version        INTEGER NOT NULL CHECK (version > 0),
    content        TEXT NOT NULL,                           -- JSON
    journal_sha256 TEXT NOT NULL REFERENCES blob (sha256),
    pdf_sha256     TEXT NOT NULL REFERENCES blob (sha256),
    created_at     TEXT NOT NULL,
    author_id      TEXT NOT NULL REFERENCES user (id),
    PRIMARY KEY (tax_year, version)
) STRICT;
CREATE INDEX year_close_journal ON year_close (journal_sha256);
CREATE INDEX year_close_pdf ON year_close (pdf_sha256);

-- Present only while a year is deleted after its retention (P7-23).
CREATE TABLE book_purge_guard (tax_year INTEGER PRIMARY KEY) STRICT;

CREATE TABLE book_deletion (
    tax_year     INTEGER PRIMARY KEY,
    deleted_at   TEXT NOT NULL,
    deleted_by   TEXT NOT NULL REFERENCES user (id),
    retain_until TEXT NOT NULL
) STRICT;

-- --- Rules: numbers ----------------------------------------------------------

CREATE TRIGGER receipt_number_follows BEFORE INSERT ON receipt
WHEN NEW.no <> coalesce((SELECT max(no) + 1 FROM receipt WHERE year = NEW.year), 1)
BEGIN SELECT RAISE(ABORT, 'receipt numbers have no gaps'); END;

CREATE TRIGGER booking_number_follows BEFORE INSERT ON booking
WHEN NEW.no <> coalesce((SELECT max(no) + 1 FROM booking WHERE tax_year = NEW.tax_year), 1)
BEGIN SELECT RAISE(ABORT, 'booking numbers have no gaps'); END;

CREATE TRIGGER period_lock_number_follows BEFORE INSERT ON period_lock
WHEN NEW.no IS NOT coalesce((SELECT max(no) + 1 FROM period_lock), 1)
BEGIN SELECT RAISE(ABORT, 'locks follow each other'); END;

-- The lock compares a version with the one before it.
CREATE TRIGGER asset_version_number_follows BEFORE INSERT ON asset_version
WHEN NEW.version <> coalesce((SELECT max(version) + 1 FROM asset_version WHERE asset_id = NEW.asset_id), 1)
BEGIN SELECT RAISE(ABORT, 'versions follow each other'); END;

CREATE TRIGGER year_close_number_follows BEFORE INSERT ON year_close
WHEN NEW.version <> coalesce((SELECT max(version) + 1 FROM year_close WHERE tax_year = NEW.tax_year), 1)
BEGIN SELECT RAISE(ABORT, 'closings follow each other'); END;

-- --- Rules: bookings ---------------------------------------------------------

CREATE TRIGGER booking_reverses_one BEFORE INSERT ON booking
WHEN NEW.reverses_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM booking b WHERE b.id = NEW.reverses_id AND b.reverses_id IS NULL
      AND b.gross = -NEW.gross AND b.day = NEW.day AND b.tax_year = NEW.tax_year
      AND b.due_on IS NEW.due_on AND b.way = NEW.way AND b.party = NEW.party AND NEW.bank_key = '')
BEGIN SELECT RAISE(ABORT, 'a reversal mirrors one booking'); END;

CREATE TRIGGER booking_line_reverses_one BEFORE INSERT ON booking_line
WHEN EXISTS (SELECT 1 FROM booking WHERE id = NEW.booking_id AND reverses_id IS NOT NULL)
  AND NOT EXISTS (
    SELECT 1 FROM booking r JOIN booking_line l ON l.booking_id = r.reverses_id
    WHERE r.id = NEW.booking_id AND l.line = NEW.line AND l.category = NEW.category
      AND l.gross = -NEW.gross AND l.vat_percent = NEW.vat_percent AND l.vat = -NEW.vat
      AND l.vat_apart = -NEW.vat_apart AND l.private = -NEW.private)
BEGIN SELECT RAISE(ABORT, 'a reversal mirrors one booking'); END;

-- The lines are written before the booking enters the audit log, never later.
CREATE TRIGGER booking_line_with_its_booking BEFORE INSERT ON booking_line
WHEN EXISTS (SELECT 1 FROM audit_event WHERE tbl = 'booking' AND row_id = NEW.booking_id)
BEGIN SELECT RAISE(ABORT, 'booking is append-only'); END;

-- One entry of a bank statement is either payments of invoices or one booking.
CREATE TRIGGER booking_bank_entry_once BEFORE INSERT ON booking
WHEN NEW.bank_key <> '' AND (
    EXISTS (SELECT 1 FROM booking b WHERE b.bank_key = NEW.bank_key AND b.bank_key <> ''
              AND NOT EXISTS (SELECT 1 FROM booking r WHERE r.reverses_id = b.id))
 OR EXISTS (SELECT 1 FROM payment p WHERE p.bank_key = NEW.bank_key AND p.bank_key <> ''
              AND NOT EXISTS (SELECT 1 FROM payment r WHERE r.reverses_id = p.id)))
BEGIN SELECT RAISE(ABORT, 'the bank entry is already booked'); END;

CREATE TRIGGER payment_bank_entry_not_booked BEFORE INSERT ON payment
WHEN NEW.bank_key <> '' AND EXISTS (
    SELECT 1 FROM booking b WHERE b.bank_key = NEW.bank_key AND b.bank_key <> ''
      AND NOT EXISTS (SELECT 1 FROM booking r WHERE r.reverses_id = b.id))
BEGIN SELECT RAISE(ABORT, 'the bank entry is already booked'); END;

CREATE TRIGGER booking_receipt_not_discarded BEFORE INSERT ON booking_receipt
WHEN (SELECT kind FROM receipt_closing WHERE receipt_id = NEW.receipt_id
      ORDER BY rowid DESC LIMIT 1) = 'discarded'
BEGIN SELECT RAISE(ABORT, 'the receipt was put aside'); END;

-- --- Rules: assets and years -------------------------------------------------

CREATE TRIGGER asset_extra_reverses_one BEFORE INSERT ON asset_extra
WHEN NEW.reverses_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM asset_extra e WHERE e.id = NEW.reverses_id AND e.reverses_id IS NULL
      AND e.asset_id = NEW.asset_id AND e.tax_year = NEW.tax_year AND e.kind = NEW.kind
      AND e.amount = -NEW.amount)
BEGIN SELECT RAISE(ABORT, 'a reversal mirrors one row'); END;

CREATE TRIGGER asset_disposal_reverses_one BEFORE INSERT ON asset_disposal
WHEN NEW.reverses_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM asset_disposal d WHERE d.id = NEW.reverses_id AND d.reverses_id IS NULL
      AND d.asset_id = NEW.asset_id AND d.day = NEW.day AND d.kind = NEW.kind
      AND d.value IS NEW.value)
BEGIN SELECT RAISE(ABORT, 'a reversal mirrors one row'); END;

CREATE TRIGGER asset_disposal_once BEFORE INSERT ON asset_disposal
WHEN NEW.reverses_id IS NULL AND EXISTS (
    SELECT 1 FROM asset_disposal d WHERE d.asset_id = NEW.asset_id AND +d.reverses_id IS NULL
      AND NOT EXISTS (SELECT 1 FROM asset_disposal r WHERE r.reverses_id = d.id))
BEGIN SELECT RAISE(ABORT, 'the asset is gone already'); END;

CREATE TRIGGER year_item_reverses_one BEFORE INSERT ON year_item
WHEN NEW.reverses_id IS NOT NULL AND NOT EXISTS (
    SELECT 1 FROM year_item i WHERE i.id = NEW.reverses_id AND i.reverses_id IS NULL
      AND i.tax_year = NEW.tax_year AND i.kind = NEW.kind AND i.amount = -NEW.amount)
BEGIN SELECT RAISE(ABORT, 'a reversal mirrors one row'); END;

-- --- Rules: locked periods (REQ-ACC-18) --------------------------------------

CREATE TRIGGER period_lock_back_needs_reason BEFORE INSERT ON period_lock
WHEN NEW.locked_until < (SELECT day FROM locked_until) AND NEW.reason = ''
BEGIN SELECT RAISE(ABORT, 'reopening a period needs a reason'); END;

CREATE TRIGGER payment_period_open BEFORE INSERT ON payment
WHEN NEW.day <= (SELECT day FROM locked_until)
BEGIN SELECT RAISE(ABORT, 'the period is locked'); END;

CREATE TRIGGER booking_period_open BEFORE INSERT ON booking
WHEN NEW.day <= (SELECT day FROM locked_until)
  OR NEW.tax_year || '-12-31' <= (SELECT day FROM locked_until)
BEGIN SELECT RAISE(ABORT, 'the period is locked'); END;

-- An asset changes every year since its first one. Once that is locked, only
-- its name and a later change of method are open.
CREATE TRIGGER asset_version_period_open BEFORE INSERT ON asset_version
WHEN (SELECT day FROM locked_until) >=
        coalesce(NEW.opening_year, substr(NEW.acquired_on, 1, 4)) || '-12-31'
  OR EXISTS (SELECT 1 FROM asset_version o WHERE o.asset_id = NEW.asset_id
        AND o.version = NEW.version - 1 AND o.void = 0
        AND (SELECT day FROM locked_until) >=
            coalesce(o.opening_year, substr(o.acquired_on, 1, 4)) || '-12-31')
BEGIN
    SELECT RAISE(ABORT, 'the period is locked') WHERE NOT EXISTS (
        SELECT 1 FROM asset_version o WHERE o.asset_id = NEW.asset_id AND o.version = NEW.version - 1
          AND o.kind = NEW.kind AND o.electric = NEW.electric AND o.acquired_on = NEW.acquired_on
          AND o.cost = NEW.cost AND o.net = NEW.net AND o.pieces = NEW.pieces
          AND o.method = NEW.method AND o.months IS NEW.months
          AND o.rate IS NEW.rate AND o.opening_year IS NEW.opening_year
          AND o.opening_value IS NEW.opening_value AND o.opening_special IS NEW.opening_special
          AND o.void = NEW.void
          AND (o.linear_from IS NEW.linear_from
               OR min(coalesce(o.linear_from, 9999), coalesce(NEW.linear_from, 9999)) || '-12-31'
                  > (SELECT day FROM locked_until)));
END;

CREATE TRIGGER asset_extra_period_open BEFORE INSERT ON asset_extra
WHEN NEW.tax_year || '-12-31' <= (SELECT day FROM locked_until)
BEGIN SELECT RAISE(ABORT, 'the period is locked'); END;

CREATE TRIGGER asset_disposal_period_open BEFORE INSERT ON asset_disposal
WHEN substr(NEW.day, 1, 4) || '-12-31' <= (SELECT day FROM locked_until)
BEGIN SELECT RAISE(ABORT, 'the period is locked'); END;

CREATE TRIGGER tax_year_version_period_open BEFORE INSERT ON tax_year_version
WHEN NEW.tax_year || '-12-31' <= (SELECT day FROM locked_until)
BEGIN SELECT RAISE(ABORT, 'the period is locked'); END;

CREATE TRIGGER year_item_period_open BEFORE INSERT ON year_item
WHEN NEW.tax_year || '-12-31' <= (SELECT day FROM locked_until)
BEGIN SELECT RAISE(ABORT, 'the period is locked'); END;

-- Only what cannot change any more is closed or deleted.
CREATE TRIGGER year_close_is_locked BEFORE INSERT ON year_close
WHEN NEW.tax_year || '-12-31' > (SELECT day FROM locked_until)
BEGIN SELECT RAISE(ABORT, 'the year is not locked'); END;

CREATE TRIGGER book_purge_guard_is_locked BEFORE INSERT ON book_purge_guard
WHEN NEW.tax_year || '-12-31' > (SELECT day FROM locked_until)
BEGIN SELECT RAISE(ABORT, 'the year is not locked'); END;

-- --- Append-only -------------------------------------------------------------

CREATE TRIGGER receipt_no_update BEFORE UPDATE ON receipt
BEGIN SELECT RAISE(ABORT, 'receipt is append-only'); END;
CREATE TRIGGER receipt_closing_no_update BEFORE UPDATE ON receipt_closing
BEGIN SELECT RAISE(ABORT, 'receipt_closing is append-only'); END;
CREATE TRIGGER booking_no_update BEFORE UPDATE ON booking
BEGIN SELECT RAISE(ABORT, 'booking is append-only'); END;
CREATE TRIGGER booking_line_no_update BEFORE UPDATE ON booking_line
BEGIN SELECT RAISE(ABORT, 'booking_line is append-only'); END;
CREATE TRIGGER booking_receipt_no_update BEFORE UPDATE ON booking_receipt
BEGIN SELECT RAISE(ABORT, 'booking_receipt is append-only'); END;
CREATE TRIGGER asset_no_update BEFORE UPDATE ON asset
BEGIN SELECT RAISE(ABORT, 'asset is append-only'); END;
CREATE TRIGGER asset_version_no_update BEFORE UPDATE ON asset_version
BEGIN SELECT RAISE(ABORT, 'asset_version is append-only'); END;
CREATE TRIGGER asset_booking_no_update BEFORE UPDATE ON asset_booking
BEGIN SELECT RAISE(ABORT, 'asset_booking is append-only'); END;
CREATE TRIGGER asset_extra_no_update BEFORE UPDATE ON asset_extra
BEGIN SELECT RAISE(ABORT, 'asset_extra is append-only'); END;
CREATE TRIGGER asset_disposal_no_update BEFORE UPDATE ON asset_disposal
BEGIN SELECT RAISE(ABORT, 'asset_disposal is append-only'); END;
CREATE TRIGGER tax_year_version_no_update BEFORE UPDATE ON tax_year_version
BEGIN SELECT RAISE(ABORT, 'tax_year_version is append-only'); END;
CREATE TRIGGER year_item_no_update BEFORE UPDATE ON year_item
BEGIN SELECT RAISE(ABORT, 'year_item is append-only'); END;
CREATE TRIGGER period_lock_no_update BEFORE UPDATE ON period_lock
BEGIN SELECT RAISE(ABORT, 'period_lock is append-only'); END;
CREATE TRIGGER period_lock_no_delete BEFORE DELETE ON period_lock
BEGIN SELECT RAISE(ABORT, 'period_lock is append-only'); END;
CREATE TRIGGER year_close_no_update BEFORE UPDATE ON year_close
BEGIN SELECT RAISE(ABORT, 'year_close is append-only'); END;
CREATE TRIGGER book_deletion_no_update BEFORE UPDATE ON book_deletion
BEGIN SELECT RAISE(ABORT, 'book_deletion is append-only'); END;
CREATE TRIGGER book_deletion_no_delete BEFORE DELETE ON book_deletion
BEGIN SELECT RAISE(ABORT, 'book_deletion is append-only'); END;

-- Deleted only as a whole tax year, after its retention (REQ-ACC-20). What
-- belongs to a year goes with that year. Receipts and assets have no year of
-- their own; a booking that still points to one keeps it.
CREATE TRIGGER booking_no_delete BEFORE DELETE ON booking
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard WHERE tax_year = OLD.tax_year)
BEGIN SELECT RAISE(ABORT, 'booking is append-only'); END;
CREATE TRIGGER booking_line_no_delete BEFORE DELETE ON booking_line
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard g JOIN booking b ON b.tax_year = g.tax_year
                 WHERE b.id = OLD.booking_id)
BEGIN SELECT RAISE(ABORT, 'booking_line is append-only'); END;
CREATE TRIGGER booking_receipt_no_delete BEFORE DELETE ON booking_receipt
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard g JOIN booking b ON b.tax_year = g.tax_year
                 WHERE b.id = OLD.booking_id)
BEGIN SELECT RAISE(ABORT, 'booking_receipt is append-only'); END;
CREATE TRIGGER asset_booking_no_delete BEFORE DELETE ON asset_booking
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard g JOIN booking b ON b.tax_year = g.tax_year
                 WHERE b.id = OLD.booking_id)
BEGIN SELECT RAISE(ABORT, 'asset_booking is append-only'); END;
CREATE TRIGGER tax_year_version_no_delete BEFORE DELETE ON tax_year_version
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard WHERE tax_year = OLD.tax_year)
BEGIN SELECT RAISE(ABORT, 'tax_year_version is append-only'); END;
CREATE TRIGGER year_item_no_delete BEFORE DELETE ON year_item
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard WHERE tax_year = OLD.tax_year)
BEGIN SELECT RAISE(ABORT, 'year_item is append-only'); END;
CREATE TRIGGER year_close_no_delete BEFORE DELETE ON year_close
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard WHERE tax_year = OLD.tax_year)
BEGIN SELECT RAISE(ABORT, 'year_close is append-only'); END;
CREATE TRIGGER receipt_no_delete BEFORE DELETE ON receipt
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard)
BEGIN SELECT RAISE(ABORT, 'receipt is append-only'); END;
CREATE TRIGGER receipt_closing_no_delete BEFORE DELETE ON receipt_closing
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard)
BEGIN SELECT RAISE(ABORT, 'receipt_closing is append-only'); END;
CREATE TRIGGER asset_no_delete BEFORE DELETE ON asset
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard)
BEGIN SELECT RAISE(ABORT, 'asset is append-only'); END;
CREATE TRIGGER asset_version_no_delete BEFORE DELETE ON asset_version
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard)
BEGIN SELECT RAISE(ABORT, 'asset_version is append-only'); END;
CREATE TRIGGER asset_extra_no_delete BEFORE DELETE ON asset_extra
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard)
BEGIN SELECT RAISE(ABORT, 'asset_extra is append-only'); END;
CREATE TRIGGER asset_disposal_no_delete BEFORE DELETE ON asset_disposal
WHEN NOT EXISTS (SELECT 1 FROM book_purge_guard)
BEGIN SELECT RAISE(ABORT, 'asset_disposal is append-only'); END;

-- --- Files -------------------------------------------------------------------

-- A file is also in use when it is a receipt or part of a closed year. Whoever
-- adds a kind of file later has to repeat all of these; a test looks for
-- forgotten ones.
DROP TRIGGER blob_no_delete;
DROP VIEW blob_use;
CREATE VIEW blob_use AS
SELECT sha256 FROM attachment
UNION ALL SELECT pdf_sha256 FROM invoice
UNION ALL SELECT pdf_sha256 FROM dunning
UNION ALL SELECT pdf_sha256 FROM prescription
UNION ALL SELECT sha256 FROM receipt
UNION ALL SELECT journal_sha256 FROM year_close
UNION ALL SELECT pdf_sha256 FROM year_close;
CREATE TRIGGER blob_no_delete BEFORE DELETE ON blob
WHEN (NOT EXISTS (SELECT 1 FROM purge_guard) AND NOT EXISTS (SELECT 1 FROM book_purge_guard))
  OR EXISTS (SELECT 1 FROM blob_use WHERE sha256 = OLD.sha256)
BEGIN SELECT RAISE(ABORT, 'blob is append-only'); END;
