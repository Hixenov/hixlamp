//! What Linux and macOS share: one copy at a time, and asking a running copy
//! for something.

use crate::store;
use std::fs::{self, File};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// The running copy. The lock goes away with the process, however it ends.
pub struct Running {
    _lock: File,
    stop: Arc<AtomicBool>,
}

impl Running {
    /// `None` when another copy is there already.
    pub fn new() -> Option<Self> {
        let home = store::home()?;
        fs::create_dir_all(&home).ok()?;
        let lock = File::create(home.join("running")).ok()?;
        lock.try_lock().ok()?;
        // Left over from before
        take_request("quit");
        take_request("seen");
        let stop = Arc::new(AtomicBool::new(false));
        use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
        for signal in [SIGTERM, SIGINT, SIGHUP] {
            let _ = signal_hook::flag::register(signal, stop.clone());
        }
        Some(Running { _lock: lock, stop })
    }

    pub fn should_stop(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || take_request("quit")
    }

    pub fn is_seen(&self) -> bool {
        take_request("seen")
    }
}

/// Asks a running copy to put the lights back and close.
pub fn quit_running() {
    request("quit");
}

/// Tells a running copy that the user has seen it.
pub fn acknowledge_running() {
    request("seen");
}

/// A file that appears is a request, and taking it away answers it.
fn request(name: &str) {
    if let Some(home) = store::home() {
        let _ = File::create(home.join(name));
    }
}

fn take_request(name: &str) -> bool {
    store::home().is_some_and(|home| fs::remove_file(home.join(name)).is_ok())
}
