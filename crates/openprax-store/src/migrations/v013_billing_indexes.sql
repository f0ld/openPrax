-- Schema v13 (P4-21): indexes, so that the billing pages stay fast with
-- 100,000 invoices. A row of `invoice` holds everything that was printed and
-- is slow to read, so the lists first pick their rows from an index alone.

CREATE INDEX invoice_sum ON invoice (id, gross) WHERE kind = 'invoice';
CREATE INDEX invoice_day ON invoice (issued_on);

DROP INDEX payment_invoice;
CREATE INDEX payment_invoice ON payment (invoice_id, amount);
CREATE INDEX payment_day ON payment (day);
