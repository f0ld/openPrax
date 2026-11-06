-- Schema v6 (P2-16): full-text index over the current text of every entry.
-- The text is folded in Rust (lowercase, umlauts and accents removed,
-- ß -> ss) and indexed with the trigram tokenizer, so any substring of three
-- or more characters matches: "schmerz" finds "Kopfschmerzen" (German
-- compounds). Derived data: rebuilt from entry_version, not audited.
-- rowid = entry.rowid.

CREATE VIRTUAL TABLE entry_fts USING fts5(text, tokenize = 'trigram');
