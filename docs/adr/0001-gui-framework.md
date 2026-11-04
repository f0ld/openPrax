# ADR-001: GUI framework

- Status: **Proposed** (to be decided by measurement in P0-05/P0-06)
- Date: 2026-11-04

## Context

The UI must meet the input-latency (< 16 ms), memory (< 150 MB idle) and installer-size
(< 40 MB) budgets of spec section 4, be fully keyboard-operable, and expose
screen-reader labels. Candidates: **Slint** (GPLv3 option, native rendering, AccessKit)
and **Tauri 2 + Svelte** (web UI, better for complex forms, uneven WebKitGTK on Linux).

## Spike

Build the same two screens in both:

1. Patient search list over 20,000 synthetic patients, filtering on each keystroke.
2. A scrolling timeline of 2,000 entries.

Measure on the reference laptop and the Framework 13:

| Metric | Slint | Tauri 2 |
| --- | --- | --- |
| Keypress-to-glyph latency (p95) | | |
| Search result update per keystroke | | |
| Timeline scroll (dropped frames) | | |
| Idle memory | | |
| Installer size | | |
| Screen reader (Orca, NVDA, VoiceOver) | | |
| Developer time for both screens | | |

## Decision

_Pending._ Slint is the provisional choice. The layering keeps the cost of switching
limited to `openprax-ui`.
