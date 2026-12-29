//! Windows: lights through the keyboard driver, a hidden window for the tray.

mod keyboard;
mod process;
mod tray;

pub use process::callers;
pub use tray::{quit_running, run};
