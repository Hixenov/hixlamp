//! What the tray app does on every system. The systems differ only in how they
//! switch the light, find the window in front and draw the icon and menu.

use crate::session::{Session, Signal, Tracker};
use crate::{hooks, pattern, store};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const TITLE: &str = "HixLamp";
/// Which lights are on. The numbers are those that Windows uses.
#[cfg_attr(not(windows), allow(dead_code))]
pub const SCROLL: u16 = 1;
#[cfg_attr(not(windows), allow(dead_code))]
pub const NUM: u16 = 2;
pub const CAPS: u16 = 4;

/// After this long without a key or the mouse, nobody is looking at the window.
pub const AWAY: Duration = Duration::from_secs(30);

/// How often sessions are looked at. The light itself is timed more finely.
const POLL: Duration = Duration::from_millis(250);
const BLINK: Duration = Duration::from_millis(30);
/// Both signals, one after the other.
const TEST: Duration = Duration::from_millis(7700);
const TEST_SECOND_PART: Duration = Duration::from_millis(4900);

/// What the app needs from the system it runs on.
pub trait Desktop {
    /// Process id of the window that has the keyboard.
    fn in_front(&self) -> Option<u32>;
    /// Whether keyboard and mouse have been still for longer than `AWAY`.
    fn is_away(&self) -> bool;
    fn is_alive(&self, session: &Session) -> bool;
    /// The lights that would be on without this program.
    fn lock_keys(&mut self) -> u16;
    /// Sets the lights. Called often, so it should write only when needed.
    fn show(&mut self, lights: u16);
    /// Leaves the lights to the system again, showing these.
    fn release(&mut self, lights: u16);
}

pub struct App<D: Desktop> {
    pub desktop: D,
    folder: Option<PathBuf>,
    enabled: bool,
    tracker: Tracker,
    /// What the sessions say. The light can differ, see `for_light`.
    status: Signal,
    shown: Signal,
    since: Instant,
    test_until: Option<Instant>,
    polled: Option<Instant>,
}

impl<D: Desktop> App<D> {
    pub fn new(desktop: D) -> Self {
        Self::with_folder(desktop, store::sessions_dir())
    }

    fn with_folder(desktop: D, folder: Option<PathBuf>) -> Self {
        let mut app = App {
            desktop,
            folder,
            enabled: true,
            tracker: Tracker::default(),
            status: Signal::Idle,
            shown: Signal::Idle,
            since: Instant::now(),
            test_until: None,
            polled: None,
        };
        // Whatever was waiting before the start is old news.
        app.look(true, Instant::now());
        app
    }

    /// Sums up all sessions. `seen` marks everything as seen.
    fn look(&mut self, seen: bool, now: Instant) {
        self.polled = Some(now);
        let Some(folder) = &self.folder else { return };
        let mut sessions = store::load(folder);
        sessions.retain(|session| {
            let alive = self.desktop.is_alive(session);
            if !alive {
                store::remove(folder, &session.id);
            }
            alive
        });
        let front = self.desktop.in_front().filter(|_| !self.desktop.is_away());
        self.status = self.tracker.signal(&sessions, |session| {
            seen || front.is_some_and(|pid| session.family.iter().any(|p| p.pid == pid))
        });
    }

    /// Moves everything on. Call again after `pace`.
    pub fn tick(&mut self, now: Instant) {
        if self.polled.is_none_or(|polled| now - polled >= POLL) {
            self.look(false, now);
        }
        if self.test_until.is_some_and(|until| now >= until) {
            self.test_until = None;
        }
        let test_left = self.test_until.map(|until| until - now);
        let signal = for_light(self.status, self.enabled, test_left);
        if signal != self.shown {
            self.shown = signal;
            self.since = now;
            if signal == Signal::Idle {
                self.release();
            }
        }
        if signal != Signal::Idle {
            let ms = (now - self.since).as_millis() as u64;
            let locks = self.desktop.lock_keys();
            let on = pattern::lit(signal, ms, locks & CAPS != 0);
            self.desktop.show(if on { locks | CAPS } else { locks & !CAPS });
        }
    }

    pub fn pace(&self) -> Duration {
        if self.shown == Signal::Idle { POLL } else { BLINK }
    }

    /// Lets the lights show the real lock keys again.
    pub fn release(&mut self) {
        let locks = self.desktop.lock_keys();
        self.desktop.release(locks);
    }

    /// The user has seen everything there is.
    pub fn acknowledge(&mut self, now: Instant) {
        self.look(true, now);
        self.tick(now);
    }

    pub fn toggle(&mut self, now: Instant) {
        self.enabled = !self.enabled;
        self.tick(now);
    }

    pub fn test(&mut self, now: Instant) {
        self.test_until = Some(now + TEST);
        self.tick(now);
    }

    pub fn view(&self) -> View {
        View { enabled: self.enabled, status: self.status }
    }
}

/// What the tray icon and its menu show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub enabled: bool,
    pub status: Signal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Toggle,
    Test,
    Connect,
    Autostart,
    Exit,
}

pub enum Entry {
    Note(&'static str),
    Separator,
    Button(Choice, &'static str),
    Check(Choice, &'static str, bool),
}

impl View {
    pub fn tooltip(self) -> &'static str {
        match (self.enabled, self.status) {
            (false, _) => "HixLamp: выключено",
            (true, Signal::Idle) => "HixLamp: всё спокойно",
            (true, Signal::Working) => "HixLamp: Claude работает",
            (true, Signal::Finished) => "HixLamp: Claude закончил",
            (true, Signal::Asking) => "HixLamp: Claude ждёт ответа",
        }
    }

    pub fn menu(self, shortcut: &'static str, autostart: bool) -> Vec<Entry> {
        let connected = is_connected();
        let state = match self.status {
            _ if !connected => "Claude Code не подключён",
            Signal::Idle => "Всё спокойно",
            Signal::Working => "Claude работает",
            Signal::Finished => "Claude закончил",
            Signal::Asking => "Claude ждёт ответа",
        };
        let connect = if connected { "Отключить Claude Code" } else { "Подключить Claude Code" };
        let start = if cfg!(windows) { "Запускать вместе с Windows" } else { "Запускать при входе в систему" };
        vec![
            Entry::Note(state),
            Entry::Note(shortcut),
            Entry::Separator,
            Entry::Check(Choice::Toggle, "Включено", self.enabled),
            Entry::Button(Choice::Test, "Проверить лампочку"),
            Entry::Separator,
            Entry::Button(Choice::Connect, connect),
            Entry::Check(Choice::Autostart, start, autostart),
            Entry::Separator,
            Entry::Button(Choice::Exit, "Выход"),
        ]
    }
}

fn is_connected() -> bool {
    hooks::settings_file().is_some_and(|file| hooks::is_connected(&file))
}

/// Connects Claude Code or takes it off again. Returns what to tell the user.
pub fn toggle_connection() -> Result<String, String> {
    let file = hooks::settings_file().ok_or("Не удалось найти папку с настройками Claude Code.")?;
    if hooks::is_connected(&file) {
        hooks::disconnect(&file)?;
        return Ok("Claude Code отключён. Остальные настройки не изменились.".into());
    }
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(match hooks::connect(&file, &program)? {
        Some(backup) => format!(
            "Claude Code подключён.\n\nКопия прежних настроек:\n{}\n\nПеред удалением HixLamp нажмите «Отключить Claude Code».",
            backup.display()
        ),
        None => "Claude Code подключён.".into(),
    })
}

/// The light calls only when the user is needed. A test shows both signals,
/// even when the program is switched off.
fn for_light(status: Signal, enabled: bool, test_left: Option<Duration>) -> Signal {
    match test_left {
        Some(left) if left > TEST_SECOND_PART => Signal::Asking,
        Some(_) => Signal::Finished,
        None if enabled && status > Signal::Working => status,
        None => Signal::Idle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{Phase, Process};
    use crate::store::temp_dir;

    #[test]
    fn the_light_is_quiet_while_claude_works() {
        assert_eq!(for_light(Signal::Idle, true, None), Signal::Idle);
        assert_eq!(for_light(Signal::Working, true, None), Signal::Idle);
        assert_eq!(for_light(Signal::Finished, true, None), Signal::Finished);
        assert_eq!(for_light(Signal::Asking, true, None), Signal::Asking);
        assert_eq!(for_light(Signal::Asking, false, None), Signal::Idle);
    }

    #[test]
    fn a_test_shows_both_signals() {
        for enabled in [true, false] {
            assert_eq!(for_light(Signal::Working, enabled, Some(TEST)), Signal::Asking);
            assert_eq!(for_light(Signal::Working, enabled, Some(TEST_SECOND_PART)), Signal::Finished);
        }
    }

    #[derive(Default)]
    struct Fake {
        front: Option<u32>,
        away: bool,
        dead: bool,
        locks: u16,
        light: Option<u16>,
        released: Option<u16>,
    }

    impl Desktop for Fake {
        fn in_front(&self) -> Option<u32> {
            self.front
        }
        fn is_away(&self) -> bool {
            self.away
        }
        fn is_alive(&self, _: &Session) -> bool {
            !self.dead
        }
        fn lock_keys(&mut self) -> u16 {
            self.locks
        }
        fn show(&mut self, lights: u16) {
            self.light = Some(lights);
        }
        fn release(&mut self, lights: u16) {
            self.released = Some(lights);
            self.light = None;
        }
    }

    const WINDOW: u32 = 50;

    fn put(folder: &std::path::Path, phase: Phase, stamp: u64) {
        let family = vec![Process { pid: 40, started: 1 }, Process { pid: WINDOW, started: 1 }];
        let session = Session { id: "a".into(), phase, stamp, agent: Some(family[0]), family };
        store::save(folder, &session).unwrap();
    }

    fn after(app: &mut App<Fake>, start: Instant, ms: u64) -> Option<u16> {
        app.tick(start + Duration::from_millis(ms));
        app.desktop.light
    }

    #[test]
    fn a_whole_turn() {
        let folder = temp_dir("whole-turn");
        let start = Instant::now();
        let mut app = App::with_folder(Fake { locks: NUM, ..Fake::default() }, Some(folder.clone()));

        put(&folder, Phase::Working, 1);
        assert_eq!(after(&mut app, start, 1000), None);
        assert_eq!(app.view().status, Signal::Working);

        put(&folder, Phase::Asking, 2);
        assert_eq!(after(&mut app, start, 2000), Some(NUM | CAPS));
        assert_eq!(after(&mut app, start, 2700), Some(NUM), "Num Lock stays lit");
        assert_eq!(app.pace(), BLINK);

        // The user comes to the window
        app.desktop.front = Some(WINDOW);
        assert_eq!(after(&mut app, start, 3000), None);
        assert_eq!(app.desktop.released, Some(NUM));
        assert_eq!(app.pace(), POLL);

        // and stays there while Claude finishes
        put(&folder, Phase::Finished, 3);
        assert_eq!(after(&mut app, start, 4000), None);
    }

    #[test]
    fn an_open_window_counts_only_while_someone_is_there() {
        let folder = temp_dir("away");
        let start = Instant::now();
        let fake = Fake { front: Some(WINDOW), away: true, ..Fake::default() };
        let mut app = App::with_folder(fake, Some(folder.clone()));
        put(&folder, Phase::Finished, 1);
        assert_eq!(after(&mut app, start, 1000), Some(CAPS));
        app.desktop.away = false;
        assert_eq!(after(&mut app, start, 2000), None);
    }

    #[test]
    fn acknowledging_and_dying_end_the_signal() {
        let folder = temp_dir("ends");
        let start = Instant::now();
        let mut app = App::with_folder(Fake::default(), Some(folder.clone()));
        put(&folder, Phase::Finished, 1);
        assert_eq!(after(&mut app, start, 1000), Some(CAPS));
        app.acknowledge(start + Duration::from_millis(1100));
        assert_eq!(app.desktop.light, None);

        put(&folder, Phase::Finished, 2);
        assert_eq!(after(&mut app, start, 2000), Some(CAPS));
        app.desktop.dead = true;
        assert_eq!(after(&mut app, start, 3000), None);
        assert!(store::load(&folder).is_empty());
    }

    #[test]
    fn old_news_at_the_start_is_not_a_call() {
        let folder = temp_dir("old-news");
        put(&folder, Phase::Finished, 1);
        let mut app = App::with_folder(Fake::default(), Some(folder));
        assert_eq!(after(&mut app, Instant::now(), 1000), None);
    }
}
