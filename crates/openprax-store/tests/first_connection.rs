//! Several threads open the very first connections of the process at the same
//! moment. SQLite reports itself ready before SQLCipher is, unless the store
//! initialises it once beforehand: "An error occurred with PRAGMA key", as
//! seen on CI on 2026-12-23. The gap is so short that this test would rarely
//! fail without the fix; with a delay built into it, it failed every time. The
//! only test in this file, because it needs a process in which nothing has
//! been opened yet.

use std::sync::{Arc, Barrier};

use openprax_crypto::MasterKey;
use openprax_store::{DataDir, PracticeInfo, Store};

#[test]
fn threads_that_open_the_first_connections_together() {
    const THREADS: usize = 16;
    let tmp = tempfile::TempDir::new().unwrap();
    let start = Arc::new(Barrier::new(THREADS));
    let workers: Vec<_> = (0..THREADS)
        .map(|i| {
            let dir = DataDir::new(tmp.path().join(i.to_string()));
            let start = start.clone();
            std::thread::spawn(move || {
                let key = MasterKey::generate();
                start.wait();
                Store::create(&dir, &key, &PracticeInfo::default()).map(drop)
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap().unwrap();
    }
}
