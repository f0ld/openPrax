-- Schema v14 (P4-26, threat T39): a random salt per audit event.
--
-- The payload hash of an event stays in the chain for ever, also after the row
-- was deleted. Without a salt it would confirm a correct guess of the deleted
-- content. The salt is not part of the event's own hash, so it can be dropped
-- with the row without breaking the chain. Events before v14 have none.
ALTER TABLE audit_event ADD COLUMN salt BLOB CHECK (salt IS NULL OR length(salt) = 32);

-- The only change an event allows: losing its salt once its row was deleted.
DROP TRIGGER audit_event_no_update;
CREATE TRIGGER audit_event_no_update BEFORE UPDATE ON audit_event
WHEN NEW.salt IS NOT NULL
  OR NEW.seq IS NOT OLD.seq OR NEW.at IS NOT OLD.at OR NEW.user_id IS NOT OLD.user_id
  OR NEW.tbl IS NOT OLD.tbl OR NEW.row_id IS NOT OLD.row_id OR NEW.op IS NOT OLD.op
  OR NEW.payload_hash IS NOT OLD.payload_hash OR NEW.prev_hash IS NOT OLD.prev_hash
  OR NEW.hash IS NOT OLD.hash
  OR NOT EXISTS (SELECT 1 FROM audit_event p WHERE p.tbl = OLD.tbl AND p.row_id = OLD.row_id
                 AND p.op = 'purge' AND p.seq > OLD.seq)
BEGIN SELECT RAISE(ABORT, 'audit_event is append-only'); END;
