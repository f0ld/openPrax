-- Schema v8 (P2-20): indexes for the access-log viewer, newest first,
-- optionally filtered by user.

CREATE INDEX access_log_at ON access_log (at);
CREATE INDEX access_log_user ON access_log (user_id, at);
