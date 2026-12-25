# ADR-010: Search for new versions

- Status: Accepted; inactive until a release key exists (P3-16). „No updater“ is
  replaced by [ADR-015](0015-one-click-update.md), everything else stands
- Date: 2026-12-23
- Ticket: P3-19

## Context

Practices must learn of security fixes, but openPrax promises not to go online
(REQ-DS-3 allows one exception, an opt-in update check). The spec named two
options: Velopack, or a minisign-verified download.

## Decision

- **No updater.** Velopack replaces the program by itself and brings its own
  installer format, next to MSI, .dmg, .deb and Flatpak. A practice should
  decide when its program changes, after a backup.
- openPrax **fetches one small signed file**, `update.json`: version, date, one
  sentence, whether it fixes a security problem, and the hash of every
  package. It shows a notice and opens the download page in the browser. It
  downloads and installs nothing.
- **Off by default.** The Inhaber can switch on a weekly search or press „Jetzt
  suchen“. The request carries the name openPrax, but no version and no
  identifier. GitHub learns the IP address; the settings and the document on
  technical measures say so.
- **Signature:** minisign format with SLH-DSA (post-quantum), checked by the
  `minisign-verify` crate, which has no dependencies. The secret key never
  touches GitHub's download servers. `RELEASE_KEYS` can hold two keys to change
  over. A fixed comment inside the signature keeps signatures for other files
  from being reused.
- **„Datei prüfen …“** compares a downloaded package with the signed hash.
  That works for unsigned packages too and does not depend on the browser.
- **Transport:** `ureq` with the TLS of Windows and macOS, and on Linux with
  the OpenSSL that SQLCipher needs anyway. TLS protects against listeners; the
  signature is what counts.
- Only later versions are shown, so an old notice cannot offer a step back.
- Not in the Flatpak: it has no network access and is updated from outside.

## Consequences

- Without a key in `RELEASE_KEYS` the settings do not show the search at all.
  Until then openPrax makes no connections, as before.
- Someone who controls the connection or the repository can hold a notice back
  („ist die neueste Version“), but cannot fake one.
- Publishing a version has one more step: write, sign and push `update.json`
  to the branch `updates` of the repository (P3-16).
