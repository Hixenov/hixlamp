//! The Caps Lock light of every keyboard, switched through systemd-logind.
//! It lets the user of the active session set lights without any other rights,
//! so this program never gets near the keys themselves.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use zbus::blocking::Connection;

const FOLDER: &str = "/sys/class/leds";
const RESCAN: Duration = Duration::from_secs(5);

struct Light {
    name: String,
    /// What was asked for last, and when.
    asked: Option<(bool, Instant)>,
}

#[derive(Default)]
pub struct Lights {
    lights: Vec<Light>,
    scanned: Option<Instant>,
    logind: Option<Connection>,
    failed: bool,
}

impl Lights {
    /// Whether a Caps light is on, whoever switched it. `None` without one.
    pub fn is_on() -> Option<bool> {
        let on: Vec<bool> = names(Path::new(FOLDER)).iter().filter_map(|name| read(name)).collect();
        (!on.is_empty()).then(|| on.contains(&true))
    }

    pub fn is_ours(&self) -> bool {
        !self.lights.is_empty()
    }

    pub fn show(&mut self, on: bool) {
        let now = Instant::now();
        if self.scanned.is_none_or(|scanned| now - scanned >= RESCAN) {
            self.scanned = Some(now);
            self.failed = false;
            let names = names(Path::new(FOLDER));
            self.lights.retain(|light| names.contains(&light.name));
            for name in names {
                if !self.lights.iter().any(|light| light.name == name) {
                    self.lights.push(Light { name, asked: None });
                }
            }
        }
        self.write(on, now);
    }

    pub fn release(&mut self, on: bool) {
        self.lights.iter_mut().for_each(|light| light.asked = None);
        self.failed = false;
        self.write(on, Instant::now());
        self.lights.clear();
        self.scanned = None;
    }

    fn write(&mut self, on: bool, now: Instant) {
        for i in 0..self.lights.len() {
            let light = &mut self.lights[i];
            // The compositor can switch the light as well, so look at the real
            // one. It may take a moment to follow.
            let waiting = light.asked.is_some_and(|(asked, at)| asked == on && now - at < Duration::from_millis(200));
            if self.failed || waiting || read(&light.name) == Some(on) {
                continue;
            }
            light.asked = Some((on, now));
            let name = light.name.clone();
            if let Err(error) = self.ask(&name, on) {
                // Tried again after the next look at the keyboards
                eprintln!("hixlamp: {name}: {error}");
                self.failed = true;
                self.logind = None;
            }
        }
    }

    fn ask(&mut self, name: &str, on: bool) -> zbus::Result<()> {
        let logind = match &self.logind {
            Some(logind) => logind,
            None => self.logind.insert(Connection::system()?),
        };
        logind.call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1/session/auto",
            Some("org.freedesktop.login1.Session"),
            "SetBrightness",
            &("leds", name, on as u32),
        )?;
        Ok(())
    }
}

/// Lights that are called like input3::capslock.
fn names(folder: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with("::capslock"))
        .collect();
    names.sort();
    names
}

fn read(name: &str) -> Option<bool> {
    let file: PathBuf = Path::new(FOLDER).join(name).join("brightness");
    Some(fs::read_to_string(file).ok()?.trim() != "0")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::temp_dir;

    #[test]
    fn only_caps_lock_lights_count() {
        let folder = temp_dir("lights");
        for name in ["input3::numlock", "input3::capslock", "phy0-led", "input12::capslock"] {
            fs::create_dir(folder.join(name)).unwrap();
        }
        assert_eq!(names(&folder), ["input12::capslock", "input3::capslock"]);
        assert!(names(&folder.join("missing")).is_empty());
    }
}
