#![windows_subsystem = "windows"]

mod app;
mod hooks;
mod icon;
mod pattern;
mod session;
mod store;
#[cfg(unix)]
mod unix;

#[cfg_attr(windows, path = "windows/mod.rs")]
#[cfg_attr(target_os = "linux", path = "linux/mod.rs")]
#[cfg_attr(target_os = "macos", path = "macos/mod.rs")]
mod platform;

use session::{Action, Session};
use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    match std::env::args().nth(1).as_deref() {
        // Whatever goes wrong here must not get in Claude's way.
        Some("--hook") => {
            handle_hook();
        }
        // For updating the program: closes the copy in the tray.
        Some("--quit") => platform::quit_running(),
        #[cfg(unix)]
        Some("--seen") => platform::acknowledge_running(),
        #[cfg(unix)]
        Some("--status") => platform::print_status(),
        #[cfg(target_os = "macos")]
        Some("--try-light") => platform::try_light(),
        _ => platform::run(),
    }
}

/// Claude Code runs this on every event, with the event as JSON on stdin.
fn handle_hook() -> Option<()> {
    let mut input = Vec::new();
    std::io::stdin().read_to_end(&mut input).ok()?;
    let event = serde_json::from_slice(&input).ok()?;
    let (id, action) = session::read_event(&event)?;
    let dir = store::sessions_dir()?;
    let phase = match action {
        Action::Remove => {
            store::remove(&dir, &id);
            return Some(());
        }
        Action::Set(phase) => phase,
    };
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_nanos() as u64;
    let (agent, family) = platform::callers();
    store::save(&dir, &Session { id, phase, stamp, agent, family }).ok()
}
