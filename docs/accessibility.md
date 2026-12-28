# Accessibility (P2-25)

Target: WCAG 2.2 AA where it applies to a desktop application (EN 301 549),
full use without a mouse (spec 4, UX principle "keyboard-driven").

## Keyboard

- Every control is reachable with Tab / Shift+Tab, including the sidebar,
  list entries (attachments, Karteikarte entries, search hits, review and
  blocked lists, ICD hits) and is activated with Enter or Space. A 2 px
  focus ring in the accent colour shows where the focus is.
- Lists with many rows also work with arrow keys and Enter (patient list,
  command palette).
- Shortcuts: Ctrl+K (command palette: every page and action), F1 (overview),
  Ctrl+N, Ctrl+Shift+F, Ctrl+D, Ctrl+R (prescription), Ctrl+M (applied
  product), Ctrl+Enter, Ctrl+L, Esc.
- The focus starts where the user types next: the shortcut scope of the
  window on entering the main screen (so shortcuts work without a click),
  the password on the unlock screen, „Nachname“ in the new-patient form, the
  quick-entry box on an open card, the correction text and the ICD search.
- The demo (`--features demo`) navigates by Tab and Enter and takes a
  snapshot of the focus ring (`50-tastatur-fokus.png`).

## Screen readers

Slint exposes the UI through AccessKit (Windows UI Automation, macOS
NSAccessibility, Linux AT-SPI). Every input has an `accessible-label`;
custom list entries have a role, a label that includes their content, and a
default action. Warnings (allergy banner, errors) are text, not colour only.

## Contrast

Fluent style colours (Slint 1.18) plus our own. All text reaches at least
4.5:1 on its background in light and dark mode; the lowest is faded
foreground at 55 % opacity (4.6:1). Only disabled controls (40 %) are
below, which WCAG exempts. Focus ring: 6.0:1 (light), 9.5:1 (dark).

## Automated checks

`crates/openprax-ui/src/a11y_check.rs` runs with the unit tests and reads
the `.slint` sources:

- every LineEdit, TextEdit, ComboBox, SpinBox and Slider has an
  `accessible-label`;
- every mouse click target is a `Pressable` or names its keyboard path in a
  `// keyboard:` comment;
- every colour literal is in a reviewed list, and every reviewed text colour
  reaches 4.5:1 on its background;
- faded foreground text stays at or above 4.5:1 on both themes.

`crates/openprax-ui/src/e2e.rs` (P3-11) drives the real window on Slint's
testing backend through the workflows of spec 7.2 the way a screen reader
does: inputs and buttons are found by their accessible label, text is
typed key by key, and shortcuts are real key events. `e2e_rx.rs` does the
same for prescriptions and products; writing and repeating a sheet use the
keyboard only. A missing label or a
lost keyboard focus fails the test.

## Font size

The setting scales the UI from 100 % to 200 % (P3-09). Layouts avoid fixed
widths that add up beyond the window: columns in lists take a share of the
visible width up to their old size, side columns have a minimum and a
maximum, rows that do not fit move their buttons onto a line of their own.
`cargo xtask screenshots` walks through every screen at 100, 150 and 200 %
(1280 × 800 by default, `--size` to change) and saves the snapshots to
`target/screenshots/<percent>/` for review.

## Not yet done

- A run with real screen readers (NVDA, VoiceOver, Orca) by a user who
  relies on one. Planned before 1.0.
- At 200 % on a 1280 × 800 window two small cuts remain (see
  `docs/bekannte-probleme.md`).
