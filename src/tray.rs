//! The app itself: a tray icon with a menu, and a timer that runs the light.

use crate::keyboard::{self, CAPS, Keyboard, NUM, SCROLL};
use crate::session::{Signal, Tracker};
use crate::{hooks, icon, pattern, process, store};
use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, VK_CAPITAL, VK_NUMLOCK, VK_SCROLL,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TITLE: &str = "HixLamp";
const CLASS: &str = "HixLampWindow";
const ICON_MESSAGE: u32 = WM_APP + 1;
const TIMER: usize = 1;
const HOTKEY: i32 = 1;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// How often sessions are looked at. The light itself is timed more finely.
const POLL: Duration = Duration::from_millis(250);
const RESCAN: Duration = Duration::from_secs(5);
/// Both signals, one after the other.
const TEST: Duration = Duration::from_millis(7700);
const TEST_SECOND_PART: Duration = Duration::from_millis(4900);
/// After this long without a key or the mouse, nobody is looking at the window.
const AWAY_MS: u32 = 30_000;

const MENU_ENABLED: usize = 1;
const MENU_TEST: usize = 2;
const MENU_CONNECT: usize = 3;
const MENU_AUTOSTART: usize = 4;
const MENU_EXIT: usize = 5;

struct App {
    window: HWND,
    icon: HICON,
    icon_size: i32,
    taskbar_created: u32,
    hotkey: bool,

    enabled: bool,
    tracker: Tracker,
    /// What the sessions say; the light can differ during a test.
    status: Signal,
    shown: Signal,
    since: Instant,
    test_until: Option<Instant>,
    polled: Option<Instant>,

    keyboards: Vec<Keyboard>,
    scanned: Option<Instant>,
}

thread_local! {
    // Menus and message boxes run the window procedure again while they are
    // open, so App is only ever borrowed for a moment and never across those.
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|app| app.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn run() {
    unsafe {
        let name = wide("HixLamp.Running");
        let _running = CreateMutexW(null(), 0, name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let class = wide(CLASS);
        let instance = GetModuleHandleW(null());
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_procedure),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..Default::default()
        });
        // Never shown, but a real window: only those hear about a new taskbar
        // and about Windows shutting down.
        let window = CreateWindowExW(
            0, class.as_ptr(), wide(TITLE).as_ptr(), WS_POPUP, 0, 0, 0, 0,
            null_mut(), null_mut(), instance, null(),
        );
        if window.is_null() {
            return;
        }
        let mut app = App {
            window,
            icon: null_mut(),
            icon_size: GetSystemMetrics(SM_CXSMICON),
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            hotkey: RegisterHotKey(window, HOTKEY, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'L' as u32) != 0,
            enabled: true,
            tracker: Tracker::default(),
            status: Signal::Idle,
            shown: Signal::Idle,
            since: Instant::now(),
            test_until: None,
            polled: None,
            keyboards: Vec::new(),
            scanned: None,
        };
        // Whatever was waiting before the start is old news.
        app.look(true);
        app.show_icon(NIM_ADD);
        APP.set(Some(app));
        SetTimer(window, TIMER, POLL.as_millis() as u32, None);

        let mut message = MSG::default();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// Asks a running copy to put the lights back and close.
pub fn quit_running() {
    unsafe {
        let window = FindWindowW(wide(CLASS).as_ptr(), null());
        if !window.is_null() {
            PostMessageW(window, WM_CLOSE, 0, 0);
        }
    }
}

impl App {
    /// Sums up all sessions. `seen` marks everything as seen.
    fn look(&mut self, seen: bool) {
        self.polled = Some(Instant::now());
        let Some(dir) = store::sessions_dir() else { return };
        let mut sessions = store::load(&dir);
        sessions.retain(|session| {
            let alive = session.agent.as_ref().is_some_and(process::is_alive);
            if !alive {
                store::remove(&dir, &session.id);
            }
            alive
        });
        let front = process::in_front().filter(|_| process::idle_ms() < AWAY_MS);
        self.status = self.tracker.signal(&sessions, |session| {
            seen || front.is_some_and(|pid| session.family.iter().any(|p| p.pid == pid))
        });
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.polled.is_none_or(|polled| now - polled >= POLL) {
            let before = self.status;
            self.look(false);
            if self.status != before {
                self.show_icon(NIM_MODIFY);
            }
        }
        if self.test_until.is_some_and(|until| now >= until) {
            self.test_until = None;
        }
        let test_left = self.test_until.map(|until| until - now);
        let signal = for_light(self.status, self.enabled, test_left);
        if signal != self.shown {
            self.shown = signal;
            self.since = now;
            let pace = if signal == Signal::Idle { POLL } else { Duration::from_millis(30) };
            unsafe { SetTimer(self.window, TIMER, pace.as_millis() as u32, None) };
            if signal == Signal::Idle {
                self.release();
                return;
            }
        }
        if signal != Signal::Idle {
            if self.scanned.is_none_or(|scanned| now - scanned >= RESCAN) {
                self.scanned = Some(now);
                keyboard::refresh(&mut self.keyboards);
            }
            let ms = (now - self.since).as_millis() as u64;
            let locks = lock_keys();
            let on = pattern::lit(signal, ms, locks & CAPS != 0);
            self.light(if on { locks | CAPS } else { locks & !CAPS });
        }
    }

    fn light(&mut self, lights: u16) {
        let now = Instant::now();
        self.keyboards.retain_mut(|keyboard| keyboard.show(lights, now));
    }

    /// Lets the lights show the real Caps Lock again.
    fn release(&mut self) {
        self.keyboards.iter_mut().for_each(Keyboard::forget);
        self.light(lock_keys());
        self.keyboards.clear();
        self.scanned = None;
    }

    fn show_icon(&mut self, action: u32) {
        let text = match (self.enabled, self.status) {
            (false, _) => "HixLamp: выключено",
            (true, Signal::Idle) => "HixLamp: всё спокойно",
            (true, Signal::Working) => "HixLamp: Claude работает",
            (true, Signal::Finished) => "HixLamp: Claude закончил",
            (true, Signal::Asking) => "HixLamp: Claude ждёт ответа",
        };
        let old = std::mem::replace(&mut self.icon, icon::create(self.icon_size, self.enabled, self.status));
        let mut data = self.icon_data();
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = ICON_MESSAGE;
        data.hIcon = self.icon;
        for (to, from) in data.szTip.iter_mut().zip(wide(text)) {
            *to = from;
        }
        unsafe {
            Shell_NotifyIconW(action, &data);
            if !old.is_null() {
                DestroyIcon(old);
            }
        }
    }

    fn icon_data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: 1,
            ..Default::default()
        }
    }
}

unsafe extern "system" fn window_procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_TIMER => {
            with_app(App::tick);
        }
        WM_HOTKEY => {
            with_app(|app| {
                app.look(true);
                app.show_icon(NIM_MODIFY);
                app.tick();
            });
        }
        ICON_MESSAGE if matches!(l as u32, WM_LBUTTONUP | WM_RBUTTONUP) => open_menu(window),
        WM_ENDSESSION if w != 0 => {
            with_app(App::release);
        }
        WM_DESTROY => {
            with_app(|app| {
                app.release();
                unsafe { Shell_NotifyIconW(NIM_DELETE, &app.icon_data()) };
            });
            unsafe { PostQuitMessage(0) };
        }
        _ => {
            // Explorer was restarted, and the icon is gone with it.
            if with_app(|app| app.taskbar_created == message) == Some(true) {
                with_app(|app| app.show_icon(NIM_ADD));
            }
            return unsafe { DefWindowProcW(window, message, w, l) };
        }
    }
    0
}

fn open_menu(window: HWND) {
    let Some((enabled, status, hotkey)) = with_app(|app| (app.enabled, app.status, app.hotkey)) else {
        return;
    };
    let connected = hooks::settings_file().is_some_and(|file| hooks::is_connected(&file));
    let state = match status {
        _ if !connected => "Claude Code не подключён",
        Signal::Idle => "Всё спокойно",
        Signal::Working => "Claude работает",
        Signal::Finished => "Claude закончил",
        Signal::Asking => "Claude ждёт ответа",
    };
    let seen = if hotkey { "Ctrl+Alt+L: прекратить мигание" } else { "Ctrl+Alt+L занято другой программой" };
    let connect = if connected { "Отключить Claude Code" } else { "Подключить Claude Code" };
    let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };

    let choice = unsafe {
        let menu = CreatePopupMenu();
        let add = |flags, id, text: &str| AppendMenuW(menu, flags, id, wide(text).as_ptr());
        add(MF_GRAYED, 0, state);
        add(MF_GRAYED, 0, seen);
        add(MF_SEPARATOR, 0, "");
        add(check(enabled), MENU_ENABLED, "Включено");
        add(MF_STRING, MENU_TEST, "Проверить лампочку");
        add(MF_SEPARATOR, 0, "");
        add(MF_STRING, MENU_CONNECT, connect);
        add(check(autostart()), MENU_AUTOSTART, "Запускать вместе с Windows");
        add(MF_SEPARATOR, 0, "");
        add(MF_STRING, MENU_EXIT, "Выход");

        let mut at = POINT::default();
        GetCursorPos(&mut at);
        // Without this the menu stays open when you click elsewhere.
        SetForegroundWindow(window);
        let choice = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, 0, window, null());
        DestroyMenu(menu);
        choice as usize
    };
    match choice {
        MENU_ENABLED => {
            with_app(|app| {
                app.enabled = !app.enabled;
                app.show_icon(NIM_MODIFY);
                app.tick();
            });
        }
        MENU_TEST => {
            with_app(|app| {
                app.test_until = Some(Instant::now() + TEST);
                app.tick();
            });
        }
        MENU_CONNECT => toggle_connection(window, connected),
        MENU_AUTOSTART => {
            if !set_autostart(!autostart()) {
                tell(window, "Не удалось изменить автозапуск.", MB_ICONWARNING);
            }
        }
        MENU_EXIT => unsafe {
            DestroyWindow(window);
        },
        _ => {}
    }
}

fn toggle_connection(window: HWND, connected: bool) {
    let result = match (hooks::settings_file(), std::env::current_exe()) {
        (Some(file), _) if connected => hooks::disconnect(&file).map(|()| {
            "Claude Code отключён. Остальные настройки не изменились.".to_string()
        }),
        (Some(file), Ok(program)) => hooks::connect(&file, &program).map(|backup| match backup {
            Some(backup) => format!(
                "Claude Code подключён.\n\nКопия прежних настроек:\n{}\n\nПеред удалением HixLamp нажмите «Отключить Claude Code».",
                backup.display()
            ),
            None => "Claude Code подключён.".to_string(),
        }),
        _ => Err("Не удалось найти папку с настройками Claude Code.".to_string()),
    };
    match result {
        Ok(text) => tell(window, &text, MB_ICONINFORMATION),
        Err(text) => tell(window, &text, MB_ICONWARNING),
    }
}

fn tell(window: HWND, text: &str, icon: MESSAGEBOX_STYLE) {
    unsafe { MessageBoxW(window, wide(text).as_ptr(), wide(TITLE).as_ptr(), icon | MB_SETFOREGROUND) };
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

/// The lights that would be on without this program.
fn lock_keys() -> u16 {
    [(VK_CAPITAL, CAPS), (VK_NUMLOCK, NUM), (VK_SCROLL, SCROLL)]
        .into_iter()
        .filter(|(key, _)| unsafe { GetKeyState(*key as i32) } & 1 != 0)
        .fold(0, |lights, (_, light)| lights | light)
}

/// What Windows should run at sign-in.
fn autostart_command() -> Option<Vec<u16>> {
    let program: PathBuf = std::env::current_exe().ok()?;
    Some(wide(&format!("\"{}\"", program.display())))
}

fn autostart() -> bool {
    let mut value = [0u16; 1024];
    let mut size = size_of_val(&value) as u32;
    let found = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide(TITLE).as_ptr(), RRF_RT_REG_SZ,
            null_mut(), value.as_mut_ptr().cast(), &mut size,
        )
    };
    found == 0 && autostart_command().is_some_and(|command| value.starts_with(&command))
}

fn set_autostart(on: bool) -> bool {
    let (key, name) = (wide(RUN_KEY), wide(TITLE));
    let result = unsafe {
        if on {
            let Some(command) = autostart_command() else { return false };
            let size = size_of_val(command.as_slice()) as u32;
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, command.as_ptr().cast(), size)
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr())
        }
    };
    result == 0
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
