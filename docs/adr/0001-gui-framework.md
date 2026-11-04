# ADR-001: GUI framework

- Status: **Accepted — Slint** (re-run on the reference laptop before v0.1)
- Date: 2026-11-04
- Spikes: `spikes/slint`, `spikes/tauri` (P0-05, P0-06)

## Context

The UI must meet the input-latency (< 16 ms), memory (< 150 MB idle) and installer-size
(< 40 MB) budgets of spec section 4, be fully keyboard-operable, and expose
screen-reader labels. Candidates: **Slint 1.18** (GPLv3 option, native rendering,
AccessKit) and **Tauri 2 + Svelte 5** (system WebView: WebKitGTK on Linux).

## Method

Both spikes load the `cargo xtask fake-data` reference dataset (20,000 patients,
first 2,000 entries), show a search field with a result list (≤ 200 rows) and a
timeline of 2,000 variable-height entries. Search is the same in-memory,
umlaut-folded substring filter in Rust in both. A scripted `--bench` run:

1. types „müller anna“ and deletes it (22 keystrokes, 30–60 ms apart) and measures
   keystroke → next rendered frame. Slint: key event dispatched to the window →
   `AfterRendering`. Tauri: `input` event → IPC search → DOM update →
   `requestAnimationFrame` + task (frame produced);
2. scrolls the timeline to the end, 40 px per step. Slint: render time per frame
   (`BeforeRendering` → `AfterRendering`). Tauri: interval between animation frames;
3. reports memory as **PSS** (proportional set size), summed over the WebKit child
   processes for Tauri, so shared libraries are not double-counted.

Machine: Framework Laptop 13, AMD Ryzen AI 9 HX 370 (24 threads), 62 GiB RAM,
GNOME on Wayland, 60 Hz. This is far faster than the reference laptop (4 cores,
8 GB); absolute numbers there will be worse, but the ratios should hold.

## Results (3 runs each)

| Metric | Slint | Tauri 2 | Budget |
| --- | --- | --- | --- |
| Keystroke → frame, p50 | 10–12 ms | 18–28 ms | |
| Keystroke → frame, p95 | 16.6–18.6 ms | 23–52 ms | < 16 ms |
| Search filter, 20,000 patients | 1–2 ms | (same Rust code) | < 50 ms |
| Scrolling 2,000 entries | 1.0 ms render/frame p50, 2.3 ms max, 0 of ~660 frames > 16 ms | 17 ms frame interval p50, 0–1 of 700 frames > 20 ms | no dropped frames |
| Memory with data loaded (PSS) | **73 MiB** | **300 MiB** | < 150 MB idle |
| Release binary (stripped) | 20 MB | 5.9 MB + system WebView | < 40 MB installer |
| Screen reader (AT-SPI) | Search field exposed as `entry` „Patientensuche“, list items labelled. Registers only when the a11y bus is enabled (as when Orca runs). | Search field exposed as `entry` „Patientensuche“, full DOM tree | labels on all controls |
| Clean release build | 2 min 08 s | 1 min 49 s + npm | |

Keystroke latency on both is dominated by waiting for the next vsync (up to
16.7 ms at 60 Hz), so a strict p95 < 16 ms is not achievable when measured to the
rendered frame. Slint's own cost per frame is ~1–2 ms; Tauri adds an IPC round
trip and a WebKit layout and paint. **Recommendation for spec section 4:** define
the latency budget as *processing time from input event to frame submitted*
(Slint: ≤ 4 ms measured) plus at most one frame of vsync wait.

Not measured: Windows (WebView2) and macOS (WKWebView), Orca/NVDA/VoiceOver
reading the content aloud (needs a manual run), and developer speed on complex
forms; both spikes took similar effort.

## Decision

**Slint.** It meets the memory budget with ample headroom (Tauri is twice over
it), halves the keystroke latency, renders a 2,000-entry timeline at ~1 ms per
frame, and exposes accessible names through AccessKit. Its 20 MB binary is well
inside the installer budget.

Tauri's strengths — smaller binary, mature HTML form and text editing — do not
outweigh a 300 MiB footprint on 8 GB practice laptops.

## Consequences

- `openprax-ui` uses Slint (GPLv3 licence option, compatible with our licence).
- Rich-text editing for entries (Markdown-lite) and complex tables are the main
  risks; build the entry editor early in P2 and keep the UI layer isolated so a
  change stays limited to `openprax-ui`.
- Re-run `spikes/slint --bench` on the reference laptop and on Windows and macOS
  before v0.1; record the numbers here.
- Every interactive Slint element needs an explicit `accessible-label` (part of the
  P2-25 accessibility pass).
