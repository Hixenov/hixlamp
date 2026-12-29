//! Linux with KDE Plasma: lights through logind, windows and lock keys from
//! KWin, the icon through the desktop's own tray protocol. On other desktops
//! the light works too, but opening a window doesn't stop it.

mod light;
mod plasma;
mod process;

pub use crate::unix::{acknowledge_running, quit_running};
pub use process::callers;

use crate::app::{self, App, CAPS, Choice, Desktop, Entry, TITLE, View};
use crate::icon;
use crate::session::Session;
use crate::unix::Running;
use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, MenuItem, StandardItem};
use light::Lights;
use plasma::Facts;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

struct Linux {
    facts: Arc<Mutex<Facts>>,
    lights: Lights,
    /// The real Caps Lock on desktops that don't tell: what the light showed
    /// before this program touched it.
    before: bool,
}

impl Linux {
    fn new() -> Self {
        Linux { facts: plasma::watch(), lights: Lights::default(), before: false }
    }
}

impl Desktop for Linux {
    fn in_front(&self) -> Option<u32> {
        self.facts.lock().unwrap().front
    }

    fn is_away(&self) -> bool {
        self.facts.lock().unwrap().away
    }

    fn is_alive(&self, session: &Session) -> bool {
        session.agent.as_ref().is_some_and(process::is_alive)
    }

    fn lock_keys(&mut self) -> u16 {
        if let Some(locks) = self.facts.lock().unwrap().locks {
            return locks;
        }
        if !self.lights.is_ours() {
            self.before = Lights::is_on().unwrap_or(false);
        }
        if self.before { CAPS } else { 0 }
    }

    fn show(&mut self, lights: u16) {
        self.lights.show(lights & CAPS != 0);
    }

    fn release(&mut self, lights: u16) {
        self.lights.release(lights & CAPS != 0);
    }
}

pub fn run() {
    let Some(running) = Running::new() else { return };
    let mut app = App::new(Linux::new());
    let (sender, choices) = mpsc::channel();
    let mut view = app.view();
    // At sign-in the panel may still be starting
    let tray = match (Tray { view, choices: sender.clone() }).assume_sni_available(true).spawn() {
        Ok(tray) => Some(tray),
        Err(error) => {
            eprintln!("hixlamp: no tray icon: {error}");
            None
        }
    };
    loop {
        let choice = match choices.recv_timeout(app.pace()) {
            Ok(choice) => Some(choice),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let now = Instant::now();
        match choice {
            Some(Choice::Toggle) => app.toggle(now),
            Some(Choice::Test) => app.test(now),
            Some(Choice::Connect) => {
                tell(&app::toggle_connection().unwrap_or_else(|error| error));
            }
            Some(Choice::Autostart) => {
                if set_autostart(!autostart()).is_err() {
                    tell("Не удалось изменить автозапуск.");
                }
            }
            Some(Choice::Exit) => break,
            None if running.is_seen() => app.acknowledge(now),
            None => app.tick(now),
        }
        if app.view() != view {
            view = app.view();
            if let Some(tray) = &tray {
                tray.update(|tray| tray.view = view);
            }
        }
        if running.should_stop() {
            break;
        }
    }
    app.release();
}

/// Prints what the program can see, for finding out why something is off.
pub fn print_status() {
    let linux = Linux::new();
    std::thread::sleep(std::time::Duration::from_secs(1));
    println!("{:?}", linux.facts.lock().unwrap());
    println!("caps light: {:?}", Lights::is_on());
}

fn tell(text: &str) {
    let show = || -> zbus::Result<()> {
        let hints = std::collections::HashMap::<&str, zbus::zvariant::Value>::new();
        zbus::blocking::Connection::session()?.call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &(TITLE, 0u32, "hixlamp", TITLE, text, Vec::<&str>::new(), hints, -1i32),
        )?;
        Ok(())
    };
    if let Err(error) = show() {
        eprintln!("hixlamp: {text} ({error})");
    }
}

fn autostart_file() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
    let config = config.or_else(|| Some(std::env::home_dir()?.join(".config")))?;
    Some(config.join("autostart/hixlamp.desktop"))
}

fn autostart() -> bool {
    autostart_file().is_some_and(|file| file.exists())
}

fn set_autostart(on: bool) -> std::io::Result<()> {
    let file = autostart_file().ok_or(std::io::ErrorKind::NotFound)?;
    if !on {
        return fs::remove_file(file);
    }
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let program = std::env::current_exe()?;
    let text = format!("[Desktop Entry]\nType=Application\nName={TITLE}\nIcon=hixlamp\nExec=\"{}\"\n", program.display());
    fs::write(file, text)
}

struct Tray {
    view: View,
    choices: Sender<Choice>,
}

impl ksni::Tray for Tray {
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        "hixlamp".into()
    }

    fn title(&self) -> String {
        TITLE.into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        [16, 22, 32, 48]
            .into_iter()
            .map(|size| {
                // Red, green, blue, alpha → alpha, red, green, blue
                let mut data = icon::draw(size, self.view);
                data.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.rotate_right(1));
                ksni::Icon { width: size, height: size, data }
            })
            .collect()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: self.view.tooltip().into(), ..Default::default() }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        self.view
            .menu("Ctrl+Alt+L: прекратить мигание", autostart())
            .into_iter()
            .map(|entry| match entry {
                Entry::Note(text) => StandardItem { label: text.into(), enabled: false, ..Default::default() }.into(),
                Entry::Separator => MenuItem::Separator,
                Entry::Button(choice, text) => {
                    StandardItem { label: text.into(), activate: send(choice), ..Default::default() }.into()
                }
                Entry::Check(choice, text, checked) => {
                    CheckmarkItem { label: text.into(), checked, activate: send(choice), ..Default::default() }.into()
                }
            })
            .collect()
    }
}

fn send(choice: Choice) -> Box<dyn Fn(&mut Tray) + Send> {
    Box::new(move |tray: &mut Tray| {
        let _ = tray.choices.send(choice);
    })
}
