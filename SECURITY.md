# Security Policy

openPrax stores health data (Art. 9 DSGVO) that practitioners must keep confidential.
We take vulnerabilities seriously.

## Reporting

Please **do not open a public issue**. Report privately via GitHub's
"Report a vulnerability" button in the Security tab of the repository.
<!-- TODO(maintainer): add a dedicated security contact address. -->
Include the affected version, steps to reproduce and the impact.

Never include real patient data in a report.

We aim to acknowledge reports within 7 days and to ship a fix for confirmed
high-severity issues within 30 days. We credit reporters unless they prefer otherwise.

## Supported versions

Pre-1.0 releases are not for production use; only the latest 0.x release receives
fixes. From 1.0 on, each stable release receives security fixes for 12 months.

## Design

See `docs/security/threat-model.md` and the key-management section of the specification.
