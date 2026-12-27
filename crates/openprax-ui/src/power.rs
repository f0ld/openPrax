//! Lock before the computer sleeps (P3-10, threat model T3).
//!
//! Each OS reports an imminent sleep in its own way (ADR-005): logind's
//! `PrepareForSleep` signal with a delay inhibitor on Linux, a suspend/resume
//! callback on Windows, `NSWorkspaceWillSleepNotification` on macOS. Where
//! none of them is available, the idle timer's wall-clock check still locks
//! right after waking.

use crate::AppWindow;

/// Starts watching; `lock` then runs on the UI thread before the system sleeps.
pub fn watch(ui: &AppWindow, lock: fn(&AppWindow)) {
    platform::watch(ui, lock);
}

/// From a notification thread: lock on the UI thread and wait until that is
/// done, at most `LOCK_WAIT`. logind delays sleep by up to 5 s by default
/// (`InhibitDelayMaxSec`), Windows by about 2 s.
#[cfg(any(target_os = "linux", windows))]
fn lock_and_wait(weak: &slint::Weak<AppWindow>, lock: fn(&AppWindow)) {
    const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(4);
    let (done, wait) = std::sync::mpsc::channel();
    let weak = weak.clone();
    let queued = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak.upgrade() {
            lock(&ui);
        }
        let _ = done.send(());
    });
    if queued.is_ok() {
        let _ = wait.recv_timeout(LOCK_WAIT);
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::time::{Duration, Instant};

    use zbus::export::ordered_stream::OrderedStreamExt;
    use zbus::{Connection, OwnedFd, Proxy};

    use slint::ComponentHandle;

    use crate::AppWindow;

    /// Wait before connecting again: short after a connection that held, longer
    /// each time while there is no logind to talk to.
    const FIRST_PAUSE: Duration = Duration::from_secs(1);
    const LONGEST_PAUSE: Duration = Duration::from_mins(5);

    pub fn watch(ui: &AppWindow, lock: fn(&AppWindow)) {
        let weak = ui.as_weak();
        let started = std::thread::Builder::new()
            .name("sleep-watch".into())
            .spawn(move || {
                let connect = || zbus::block_on(Connection::system());
                keep_running(connect, "org.freedesktop.login1", || {
                    super::lock_and_wait(&weak, lock);
                });
            });
        if let Err(e) = started {
            eprintln!("Sperren vor dem Ruhezustand nicht verfügbar: {e}");
        }
    }

    /// Connects again whenever the connection is lost. Otherwise openPrax would
    /// go on without the lock before sleep and nobody would notice: after a
    /// restart of the bus, or because another program cut it off
    /// (RUSTSEC-2026-0724).
    pub(super) fn keep_running(
        connect: impl Fn() -> zbus::Result<Connection>,
        service: &str,
        mut on_sleep: impl FnMut(),
    ) -> ! {
        let mut pause = FIRST_PAUSE;
        let mut reported = false;
        loop {
            let begin = Instant::now();
            let result =
                connect().and_then(|bus| zbus::block_on(run(&bus, service, &mut on_sleep)));
            if begin.elapsed() > LONGEST_PAUSE {
                pause = FIRST_PAUSE;
            }
            // Once is enough: without logind this goes on for as long as
            // openPrax is open.
            if let (Err(e), false) = (&result, reported) {
                eprintln!("Sperren vor dem Ruhezustand nicht verfügbar (logind): {e}");
                reported = true;
            }
            std::thread::sleep(pause);
            pause = (pause * 2).min(LONGEST_PAUSE);
        }
    }

    /// Holds a delay inhibitor, so logind waits for `on_sleep` before
    /// suspending; takes a new one after waking. Returns when the bus closes.
    pub(super) async fn run(
        bus: &Connection,
        service: &str,
        mut on_sleep: impl FnMut(),
    ) -> zbus::Result<()> {
        let manager = Proxy::new(
            bus,
            service,
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
        )
        .await?;
        // Subscribe before inhibiting, so no signal falls in between.
        let mut signals = manager.receive_signal("PrepareForSleep").await?;
        let mut inhibitor = Some(inhibit(&manager).await?);
        while let Some(signal) = signals.next().await {
            let going_to_sleep: bool = signal.body().deserialize()?;
            if going_to_sleep {
                on_sleep();
                // Closing the descriptor lets the sleep go ahead.
                inhibitor = None;
            } else if inhibitor.is_none() {
                inhibitor = inhibit(&manager).await.ok();
            }
        }
        drop(inhibitor);
        Ok(())
    }

    async fn inhibit(manager: &Proxy<'_>) -> zbus::Result<OwnedFd> {
        manager
            .call(
                "Inhibit",
                &(
                    "sleep",
                    "openPrax",
                    "Praxisdaten vor dem Ruhezustand sperren",
                    "delay",
                ),
            )
            .await
    }
}

#[cfg(windows)]
#[allow(unsafe_code)] // ADR-005: Windows API call, no safe wrapper available
mod platform {
    use std::ffi::c_void;
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Power::{
        DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerRegisterSuspendResumeNotification,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_APMSUSPEND};

    use slint::ComponentHandle;

    use crate::AppWindow;

    /// The window and the function that locks it.
    type Target = (slint::Weak<AppWindow>, fn(&AppWindow));

    /// The callback has no other way to reach the window.
    static TARGET: OnceLock<Target> = OnceLock::new();

    pub fn watch(ui: &AppWindow, lock: fn(&AppWindow)) {
        if TARGET.set((ui.as_weak(), lock)).is_err() {
            return;
        }
        // Needs no window, unlike WM_POWERBROADCAST, which winit does not pass on.
        let params = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(on_power_event),
            Context: std::ptr::null_mut(),
        }));
        let mut registration: *mut c_void = std::ptr::null_mut();
        // SAFETY: with DEVICE_NOTIFY_CALLBACK the recipient is a pointer to
        // DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS; it is leaked, so it stays valid
        // as long as the registration (the rest of the process). `registration`
        // is a valid out pointer.
        let status = unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                std::ptr::from_mut(params).cast(),
                &raw mut registration,
            )
        };
        if status != ERROR_SUCCESS {
            eprintln!("Sperren vor dem Ruhezustand nicht verfügbar (Fehler {status})");
        }
    }

    /// Called by Windows on one of its threads.
    unsafe extern "system" fn on_power_event(
        _context: *const c_void,
        kind: u32,
        _setting: *const c_void,
    ) -> u32 {
        if kind == PBT_APMSUSPEND
            && let Some((weak, lock)) = TARGET.get()
        {
            super::lock_and_wait(weak, *lock);
        }
        ERROR_SUCCESS
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)] // ADR-005: AppKit call, no safe wrapper available
mod platform {
    use std::ptr::NonNull;

    use block2::RcBlock;
    use objc2_app_kit::{NSWorkspace, NSWorkspaceWillSleepNotification};
    use objc2_foundation::{NSNotification, NSOperationQueue};

    use slint::ComponentHandle;

    use crate::AppWindow;

    pub fn watch(ui: &AppWindow, lock: fn(&AppWindow)) {
        let weak = ui.as_weak();
        // Delivered on the main queue, which is the UI thread: lock right
        // away, before control returns to the system.
        let block = RcBlock::new(move |_: NonNull<NSNotification>| {
            if let Some(ui) = weak.upgrade() {
                lock(&ui);
            }
        });
        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        // SAFETY: the notification name is an AppKit constant that lives for
        // the whole process. The block runs only on the main queue, the
        // thread that created it, so it need not be sendable. The observer
        // is never removed, so it is kept alive for the rest of the process.
        let observer = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceWillSleepNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &block,
            )
        };
        std::mem::forget(observer);
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod platform {
    use crate::AppWindow;

    /// No sleep notification here; the wall-clock check locks after waking.
    pub fn watch(_ui: &AppWindow, _lock: fn(&AppWindow)) {}
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::io::Read;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use zbus::{Connection, OwnedFd, block_on};

    /// Stands in for logind; each `Inhibit` hands out the write end of a new
    /// pipe, so the test sees when the watcher closes it.
    struct FakeLogind {
        inhibits: Arc<AtomicU32>,
        read_ends: mpsc::Sender<std::io::PipeReader>,
    }

    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl FakeLogind {
        fn inhibit(&self, what: &str, who: &str, why: &str, mode: &str) -> OwnedFd {
            assert_eq!((what, who, mode), ("sleep", "openPrax", "delay"));
            assert!(!why.is_empty());
            self.inhibits.fetch_add(1, Ordering::SeqCst);
            let (reader, writer) = std::io::pipe().unwrap();
            self.read_ends.send(reader).unwrap();
            std::os::fd::OwnedFd::from(writer).into()
        }
    }

    /// Reads until the last write end is closed; false after the timeout.
    fn closed_within(mut reader: std::io::PipeReader, timeout: Duration) -> bool {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = reader.read_to_end(&mut Vec::new());
            let _ = tx.send(());
        });
        rx.recv_timeout(timeout).is_ok()
    }

    #[test]
    fn inhibits_locks_before_sleep_and_inhibits_again_after_waking() {
        // Needs a session bus (`dbus-run-session cargo test` where none runs).
        let Ok(probe) = block_on(Connection::session()) else {
            eprintln!("skipped: no D-Bus session bus");
            return;
        };
        drop(probe);
        let service = format!("org.openprax.Test.Logind{}", std::process::id());
        let inhibits = Arc::new(AtomicU32::new(0));
        let (read_tx, read_rx) = mpsc::channel();
        let server = block_on(
            zbus::connection::Builder::session()
                .name(service.as_str())
                .serve_at(
                    "/org/freedesktop/login1",
                    FakeLogind {
                        inhibits: inhibits.clone(),
                        read_ends: read_tx,
                    },
                )
                .build(),
        )
        .unwrap();

        let (slept_tx, slept_rx) = mpsc::channel();
        let watcher_service = service.clone();
        std::thread::spawn(move || {
            let bus = block_on(Connection::session()).unwrap();
            let _ = block_on(super::platform::run(&bus, &watcher_service, || {
                slept_tx.send(()).unwrap();
            }));
        });

        let first = read_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("inhibitor taken");
        let emit = |going_to_sleep: bool| {
            block_on(server.emit_signal(
                None::<()>,
                "/org/freedesktop/login1",
                "org.freedesktop.login1.Manager",
                "PrepareForSleep",
                &(going_to_sleep,),
            ))
            .unwrap();
        };
        emit(true);
        slept_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("locked before sleep");
        assert!(
            closed_within(first, Duration::from_secs(5)),
            "inhibitor released"
        );

        emit(false);
        let second = read_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("inhibitor taken again");
        assert_eq!(inhibits.load(Ordering::SeqCst), 2);
        assert!(
            !closed_within(second, Duration::from_millis(200)),
            "new inhibitor held"
        );
    }

    /// A lost connection must not end the watching: the next sleep locks again.
    #[test]
    fn a_lost_connection_is_made_again() {
        let Ok(probe) = block_on(Connection::session()) else {
            eprintln!("skipped: no D-Bus session bus");
            return;
        };
        drop(probe);
        let service = format!("org.openprax.Test.Again{}", std::process::id());
        let (read_tx, read_rx) = mpsc::channel();
        let server = block_on(
            zbus::connection::Builder::session()
                .name(service.as_str())
                .serve_at(
                    "/org/freedesktop/login1",
                    FakeLogind {
                        inhibits: Arc::new(AtomicU32::new(0)),
                        read_ends: read_tx,
                    },
                )
                .build(),
        )
        .unwrap();

        let (bus_tx, bus_rx) = mpsc::channel();
        let (slept_tx, slept_rx) = mpsc::channel();
        let watcher_service = service.clone();
        std::thread::spawn(move || {
            let connect = || {
                let bus = block_on(Connection::session())?;
                bus_tx.send(bus.clone()).unwrap();
                Ok(bus)
            };
            super::platform::keep_running(connect, &watcher_service, || {
                slept_tx.send(()).unwrap();
            });
        });

        let wait = Duration::from_secs(10);
        let first = read_rx.recv_timeout(wait).expect("inhibitor taken");
        block_on(bus_rx.recv_timeout(wait).unwrap().close()).unwrap();
        assert!(
            closed_within(first, wait),
            "a lost watcher holds up nothing"
        );

        let second = read_rx.recv_timeout(wait).expect("connected again");
        block_on(server.emit_signal(
            None::<()>,
            "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager",
            "PrepareForSleep",
            &(true,),
        ))
        .unwrap();
        slept_rx.recv_timeout(wait).expect("locked before sleep");
        assert!(closed_within(second, wait), "inhibitor released");
    }
}
