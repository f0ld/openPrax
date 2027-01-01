-- Schema v18: the list of fees the prices for a patient come from.

-- What „Preise aus“ said when services were last recorded for the patient. It
-- is only proposed again, so it is kept like a draft: no history and no event
-- in the audit log. What was charged is in the services themselves. Without a
-- row it is the price list of the practice.
CREATE TABLE patient_fee_list (
    patient_id TEXT PRIMARY KEY REFERENCES patient (id),
    -- NULL = „Beihilfe des Bundes“, which comes with the program.
    list_id    TEXT REFERENCES fee_list (id)
) STRICT;
