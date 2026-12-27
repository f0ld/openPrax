# Security Policy

openPrax stores health data (Art. 9 DSGVO) that practitioners must keep confidential.
We take vulnerabilities seriously.

## Reporting

Please **do not open a public issue**. Report privately via GitHub's
"Report a vulnerability" button in the Security tab of the repository.
Include the affected version, steps to reproduce and the impact.

Never include real patient data in a report.

We aim to acknowledge reports within 7 days and to ship a fix for confirmed
high-severity issues within 30 days. We credit reporters unless they prefer otherwise.

## Supported versions

Pre-1.0 releases are not for production use; only the latest 0.x release receives
fixes. From 1.0 on, each stable release receives security fixes for 12 months.

## Release keys

openPrax installs a new version only if `update.json` on the branch `updates`
is signed with one of these keys (minisign format, SLH-DSA):

- Release key: `U0zO6Q2VHSiV0MgsenjoFQmpeI8Qg97eCES8dCyQpqrHky0IiN1E+7J0`
- Reserve, used only if the first one is lost: `U0xDQku5DE5Z0k+0RJiZQEj227AejWfIXAxElWOIyyX/ewwedK89EER2`

`update.json` holds the SHA-256 hash of every package. To check it by hand
(`cargo install rsign2`):

    rsign verify update.json -P U0zO6Q2VHSiV0MgsenjoFQmpeI8Qg97eCES8dCyQpqrHky0IiN1E+7J0

The secret keys are not on GitHub. If a key in the source differs from this
page, or this page has changed without a note in the changelog, please report it.

## Design

See `docs/security/threat-model.md` and the key-management section of the specification.
