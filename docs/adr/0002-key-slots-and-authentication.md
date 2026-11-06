# ADR-002: Key slots and authentication

- Status: Accepted
- Date: 2026-11-04

## Context

Spec 9.1 requires a random master key (MK) that encrypts the database, wrapped once
per user password and once by a recovery key. Spec 6.1 lists a `password_hash` column
in `user`. But the database can only be opened after MK is known, so the wrapped
copies must live outside it, and checking a password against a hash inside the
database would be circular.

## Decision

- The wrapped copies of MK live in `keyslots.json` next to the database. Each slot holds
  Argon2id parameters, salt, nonce and an XChaCha20-Poly1305 ciphertext of MK. The AEAD
  tag authenticates the password: a slot that unwraps proves the password.
- The `user` table has **no `password_hash` column**. It holds identity, role and
  `active`; `keyslots.json` holds `user_id` and `login` per slot.
- Deactivating a user deletes their key slot. Reactivation needs a new password.
- The recovery key is 32 Crockford-Base32 characters (160 bits), stretched with the same
  Argon2id parameters.
- `keyslots.json` is written atomically (temp file, fsync, rename). The data directory
  is mode 0700 on Unix.

## Consequences

- `keyslots.json` reveals login names and the number of users, but no patient data.
  This is accepted.
- An attacker who can write the file can delete slots (denial of service) but cannot
  add a working slot without MK. Backups include the file.
- Unlock time is dominated by one Argon2id run (≈ 0.1 s measured on the dev machine,
  budget 1.5 s).
- Changing a password rewraps one slot; data is never re-encrypted.
