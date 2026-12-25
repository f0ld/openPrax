# ADR-015: Installing a new version with one click

- Status: Accepted; active since 0.1.0-alpha.3
- Date: 2026-12-25
- Ticket: P3-34
- Changes: ADR-010 („no updater“)

## Context

ADR-010 shows a notice and leaves the rest to the user: open a web page, choose
one of a dozen files, make it executable, back up, replace the old one. People
who are not at home with computers do not do that, and stay on a version with
known security holes. That is the greater danger.

## Decision

- **A click, never by itself.** The start page shows the new version with „Jetzt
  aktualisieren“. Only the Inhaber can press it. There is no download in the
  background and no reminder that covers the work.
- **What gets installed is decided by the signed notice alone** (ADR-010). The
  package is chosen by its name in there, loaded from the release on GitHub and
  compared with the signed hash while it is written. If it differs, it is
  deleted. The version has to be later than the running one.
- **First the backup, then the new version.** openPrax closes the way it always
  does. If the backup fails, or the practice is locked or closed without one,
  the update is dropped: a new version may change the database.
- **The program is replaced after the practice is closed**, by the last lines of
  `main`:
  - *AppImage:* the download lies next to the running file and takes its place
    in one step (`rename`). A power failure leaves the old or the new file,
    never half of one.
  - *MSI:* Windows Installer, with a progress window and the usual question for
    permission, into the same folder. Then openPrax starts, also after a „No“.
  - *.deb and .dmg:* openPrax opens the checked file, the system does the rest.
    Installing a package needs a password that openPrax should not ask for.
  - *Flatpak, ZIP, tar.gz, built from source:* the notice with the download page
    as before.
- **The next start says whether it worked.** The version that was about to be
  installed is kept in the settings file and compared with the running one.
- **Asked once.** The search stays off until the Inhaber has said yes on the
  start page. Both answers look the same.
- **No library.** Velopack, `self_update` and AppImageUpdate bring their own
  formats, servers or signatures. What is needed are 300 lines and `rename`.

## Publishing

`packaging/publish-update.sh` runs on the computer of the maintainer after the
release is published: it loads the packages, compares them with
`SHA256SUMS.txt`, writes `update.json`, has it signed with `rsign`, checks it
with the code openPrax uses and pushes it to the branch `updates`. The secret
key is never on GitHub. Whoever takes over the GitHub account can therefore
replace the files, but no openPrax will install them.

## Consequences

- The signature covers what GitHub has built. That this comes from the public
  source is shown by the reproducible build (P3-17), for Linux on x86_64.
- If the release key is stolen, its owner can install programs in every
  practice, given access to the repository as well. It belongs on one computer
  with a password and on one stored copy, nowhere else.
- If the key is lost, no openPrax can be reached anymore: every practice has to
  install the next version by hand. Therefore `RELEASE_KEYS` has a second key,
  made at the same time and kept offline.
- Going back to an older version is not offered. The backup from before the
  update and the older package from the download page make it possible.
- The program can only be replaced by somebody who may write to its folder. For
  an AppImage in `/opt` the notice says so.
