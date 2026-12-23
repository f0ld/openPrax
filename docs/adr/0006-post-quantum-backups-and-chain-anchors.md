# ADR-006: Post-quantum backup keys and chain anchors

- Status: Accepted
- Date: 2026-12-23
- Amends: ADR-004

## Context

**Backup key.** ADR-004 encrypts backups to an X25519 key. `age` 0.13 deprecates
X25519 recipients in favour of a hybrid of ML-KEM-768 and X25519, because a
future quantum computer could open files that were copied today. Treatment
records are kept for ten years and more, so this horizon matters. It is
defence in depth, not a fix for an open hole: the database inside a backup is
also encrypted with the master key (AES-256), which such a computer does not
break. Changing the format is cheapest now, before real practices have backups.

**Anchors.** The hash chain shows every later change, except one made by someone
who holds the key and rebuilds the whole database with a new chain (threat T6,
legal review L-01). Only a chain head kept outside the database exposes that.

## Decision

- Backups are encrypted to `age::pq` (`mlkem768x25519`). The container version
  goes from 1 to 2; nothing else in the layout changes.
- The first backup after the update replaces the practice's X25519 key in
  `keyslots.json` and logs it. Version 1 backups carry their own sealed key in
  their header, so they stay readable with a password or the recovery key.
- Every backup manifest already holds the chain head. `Store::check_anchors`
  compares the heads of all backups in a folder with the live chain. It runs
  with every backup and with `openprax-cli verify`.
- A backup whose head is not in the chain is reported and **never rotated out**,
  because it may be evidence.
- Every Karteikarte PDF prints the chain head and the time („Prüfwert des
  Änderungsprotokolls“). `openprax-cli verify --expect-head <Prüfwert>` checks it.

## Consequences

- openPrax 0.1.0-alpha.1 cannot read version 2 backups. It says „unbekannte
  Sicherungsversion 2“.
- A mismatch has an innocent cause too: the practice was restored from an older
  backup and continued from there. The message names both causes; software cannot
  tell them apart.
- A mismatched backup that is never rotated out can keep a record that was
  deleted after its retention ended (docs/assumptions.md, A-02).
- Anchors prove as much as the place they are kept in: someone who can also
  replace every backup and printout can still hide a rebuild.
