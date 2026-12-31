# ADR-005: Lock before sleep, and the one exception to „no unsafe“

- Status: Accepted
- Date: 2026-11-12

## Context

P3-10 / threat model T3: the key must be gone from memory *before* the
computer sleeps, not only right after it wakes. The wall-clock check of the
idle timer (P1-07) locks after waking, but during sleep the master key stays
in RAM. Each OS announces sleep differently, and winit (Slint's windowing
layer) passes none of these announcements on:

- Linux: logind sends `PrepareForSleep(true)` on the system bus and waits for
  holders of a *delay* inhibitor (up to `InhibitDelayMaxSec`, default 5 s).
- Windows: `WM_POWERBROADCAST` is *sent* to window procedures, so winit's
  message hook never sees it. `PowerRegisterSuspendResumeNotification` with a
  callback needs no window; Windows waits about 2 s for the callback.
- macOS: AppKit posts `NSWorkspaceWillSleepNotification` on the main thread.

No maintained crate wraps these safely. Calling the Windows and macOS APIs
needs `unsafe`, which spec 9.3 and CONTRIBUTING rule out for our own code.

## Decision

- `openprax-ui/src/power.rs` watches for sleep and runs the normal `lock`
  (save the draft, drop the session, wipe the key) on the UI thread.
- Linux: zbus, on a thread of its own, a delay inhibitor held from start; on
  `PrepareForSleep(true)` lock, then close the inhibitor; take a new one after
  waking. Safe code. If the connection to the bus is lost, it is made again
  (since 2026-12-27): before, the lock was gone until the next start, and
  nobody was told. Any program that may write to the bus could cause that
  (RUSTSEC-2026-0724), so our own connection uses zbus 6.9 or later; since
  2026-12-31 6.10 or later, because one message could use up the memory
  (RUSTSEC-2026-0740). Slint's version 5 has both corrections since 5.19.2.
- Windows: `PowerRegisterSuspendResumeNotification` (windows-sys); the
  callback asks the UI thread to lock and waits up to 4 s.
- macOS: an observer on NSWorkspace's notification centre (objc2-app-kit),
  delivered on the main queue, which locks directly.
- **Exception to the unsafe rule:** only the Windows and macOS modules in
  `power.rs` carry `#[allow(unsafe_code)]`, each with a SAFETY comment. They
  call nothing but these two OS functions. The crate keeps
  `unsafe_code = "deny"`, every other module stays free of `unsafe`, and any
  further exception needs its own ADR.
- No new crates: zbus, windows-sys, objc2-app-kit, objc2-foundation and
  block2 were already in the dependency tree through Slint, winit and rfd.
  Since 2026-12-27 zbus is there twice: Slint still needs version 5.

## Consequences

- If the OS gives no notice (power loss, forced sleep, no logind such as in
  some containers), the existing wall-clock check still locks after waking.
- If the UI thread is blocked when sleep is announced (a native file dialog,
  or a backup holding the session), the lock is queued and runs after waking,
  or when the backup finishes; the watcher does not hold up sleep longer than
  4 s.
- The Linux path has an automated test against a fake logind on a private
  session bus (`dbus-run-session` in CI). The Windows and macOS paths are only
  compiled and linted in CI and need a manual sleep test on real machines.
