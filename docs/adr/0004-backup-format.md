# ADR-004: Backup format and attachment storage

- Status: Accepted; backup key and container version amended by ADR-006
- Date: 2026-11-04

## Attachments (P1-08)

- Content-addressed by plaintext SHA-256 and deduplicated. The hash is stored
  only inside the encrypted database (`blob` table, schema v2).
- Each blob is sealed (XChaCha20-Poly1305) with its own random data key; the
  SHA-256 is bound as associated data, so swapping files is detected.
- The data key is sealed under the master key and stored in the `blob` row.
- **Deviation from spec 5.3:** the file on disk is named by
  `SHA-256("openprax/blob-name/v2" ‖ MK ‖ DK ‖ sha256)`, not by the plain
  SHA-256. A plain content hash as file name would let anyone holding a known
  file confirm that the practice stores it.
- The data key (DK) is part of the name since 1 January 2027. Before (`v1`,
  without it), a file that was added again after an older backup had been
  restored got another key but the same name. The target already had a file of
  that name, so the next backup kept the old one, which the new key does not
  open. Names are stored in the `blob` row, so files with a `v1` name stay
  valid. Only a full check (`BlobCheck::All`) finds a target that was affected;
  a backup into an empty folder heals it.

## Backups (P1-09, P1-10)

A backup target holds `openprax-<UTC time>Z[-n].opbak` files and a shared
`blobs/` folder. Blobs are immutable and already sealed, so they are copied
once and shared by all snapshots.

```text
.opbak = "OPRAXBAK" ‖ 0x01 ‖ len u32 BE ‖ keyslots.json ‖ age(tar{manifest.json, praxis.opdb})
```

- `praxis.opdb` is a SQLCipher copy made with the online backup API (same key).
- The age layer uses an X25519 identity created at the first backup. Its secret
  is sealed under the master key in `keyslots.json`, which travels in the
  cleartext header. Any user password or the recovery key therefore restores a
  backup on a new machine; nothing else is needed.
- `manifest.json` records the time, schema version, chain head and blob list.
- Every backup is verified after writing: decrypt, integrity check, audit chain
  verification, chain head matches the manifest, all blobs present, new blobs
  decrypted. Rotation (7 daily / 4 weekly / 12 monthly, newest per period) runs
  only after a backup verified.
- Restore requires an empty target directory and verifies the result the same way.
  „Wiederherstellung testen“ restores into a temporary directory; the outcome is
  recorded in the audit log, and the UI asks again after 90 days.

## Consequences

- Blobs that are no longer referenced by any kept snapshot are not yet removed
  from `blobs/`. Needed only once records can be purged (P2-19).
- Backups are as strong as the weakest user password (Argon2id-protected).
