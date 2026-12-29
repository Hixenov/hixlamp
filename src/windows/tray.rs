//! The tray icon with its menu, and the timer that runs the app.

use super::keyboard::{self, Keyboard};
use super::process;
use crate::app::{self, App, AWAY, CAPS, Choice, Desktop, Entry, NUM, SCROLL, TITLE};
use crate::icon;
use crate::session::Session;
use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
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

const CLASS: &str = "HixLampWindow";
const ICON_MESSAGE: u32 = WM_APP + 1;
const TIMER: usize = 1;
const HOTKEY: i32 = 1;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

const RESCAN: Duration = Duration::from_secs(5);

/// Everything that belongs to the hidden window.
struct Tray {
    app: App<Windows>,
    window: HWND,
    icon: HICON,
    icon_size: i32,
    taskbar_created: u32,
    hotkey: bool,
    pace: Duration,
}

thread_local! {
    // Menus and message boxes run the window procedure again while they are
    // open, so this is only ever borrowed for a moment and never across those.
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

fn with_tray<T>(f: impl FnOnce(&mut Tray) -> T) -> Option<T> {
    TRAY.with(|tray| tray.try_borrow_mut().ok()?.as_mut().map(f))
}

#[derive(Default)]
struct Windows {
    keyboards: Vec<Keyboard>,
    scanned: Option<Instant>,
}

impl Desktop for Windows {
    fn in_front(&self) -> Option<u32> {
        process::in_front()
    }

    fn is_away(&self) -> bool {
        process::idle() >= AWAY
    }

    fn is_alive(&self, session: &Session) -> bool {
        session.agent.as_ref().is_some_and(process::is_alive)
    }

    fn lock_keys(&mut self) -> u16 {
        [(VK_CAPITAL, CAPS), (VK_NUMLOCK, NUM), (VK_SCROLL, SCROLL)]
            .into_iter()
            .filter(|(key, _)| unsafe { GetKeyState(*key as i32) } & 1 != 0)
            .fold(0, |lights, (_, light)| lights | light)
    }

    fn show(&mut self, lights: u16) {
        let now = Instant::now();
        if self.scanned.is_none_or(|scanned| now - scanned >= RESCAN) {
            self.scanned = Some(now);
            keyboard::refresh(&mut self.keyboards);
        }
        self.keyboards.retain_mut(|keyboard| keyboard.show(lights, now));
    }

    fn release(&mut self, lights: u16) {
        for mut keyboard in self.keyboards.drain(..) {
            keyboard.forget();
            keyboard.show(lights, Instant::now());
        }
        self.scanned = None;
    }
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
        let app = App::new(Windows::default());
        let pace = app.pace();
        let mut tray = Tray {
            app,
            window,
            icon: null_mut(),
            icon_size: GetSystemMetrics(SM_CXSMICON),
            taskbar_created: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            hotkey: RegisterHotKey(window, HOTKEY, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'L' as u32) != 0,
            pace,
        };
        tray.show_icon(NIM_ADD);
        TRAY.set(Some(tray));
        SetTimer(window, TIMER, pace.as_millis() as u32, None);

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

impl Tray {
    /// Lets the app do something, then brings icon and timer up to date.
    fn run(&mut self, f: impl FnOnce(&mut App<Windows>, Instant)) {
        let before = self.app.view();
        f(&mut self.app, Instant::now());
        if self.app.view() != before {
            self.show_icon(NIM_MODIFY);
        }
        if self.app.pace() != self.pace {
            self.pace = self.app.pace();
            unsafe { SetTimer(self.window, TIMER, self.pace.as_millis() as u32, None) };
        }
    }

    fn show_icon(&mut self, action: u32) {
        let view = self.app.view();
        let old = std::mem::replace(&mut self.icon, create_icon(self.icon_size, view));
        let mut data = self.icon_data();
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = ICON_MESSAGE;
        data.hIcon = self.icon;
        for (to, from) in data.szTip.iter_mut().zip(wide(view.tooltip())) {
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
            with_tray(|tray| tray.run(App::tick));
        }
        WM_HOTKEY => {
            with_tray(|tray| tray.run(App::acknowledge));
        }
        ICON_MESSAGE if matches!(l as u32, WM_LBUTTONUP | WM_RBUTTONUP) => open_menu(window),
        WM_ENDSESSION if w != 0 => {
            with_tray(|tray| tray.app.release());
        }
        WM_DESTROY => {
            with_tray(|tray| {
                tray.app.release();
                unsafe { Shell_NotifyIconW(NIM_DELETE, &tray.icon_data()) };
            });
            unsafe { PostQuitMessage(0) };
        }
        _ => {
            // Explorer was restarted, and the icon is gone with it.
            if with_tray(|tray| tray.taskbar_created == message) == Some(true) {
                with_tray(|tray| tray.show_icon(NIM_ADD));
            }
            return unsafe { DefWindowProcW(window, message, w, l) };
        }
    }
    0
}

fn open_menu(window: HWND) {
    let Some((view, hotkey)) = with_tray(|tray| (tray.app.view(), tray.hotkey)) else {
        return;
    };
    let shortcut = if hotkey { "Ctrl+Alt+L: прекратить мигание" } else { "Ctrl+Alt+L занято другой программой" };
    let entries = view.menu(shortcut, autostart());
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        for (i, entry) in entries.iter().enumerate() {
            let (flags, text) = match entry {
                Entry::Note(text) => (MF_GRAYED, *text),
                Entry::Separator => (MF_SEPARATOR, ""),
                Entry::Button(_, text) | Entry::Check(_, text, false) => (MF_STRING, *text),
                Entry::Check(_, text, true) => (MF_CHECKED, *text),
            };
            // Zero would mean that nothing was chosen
            AppendMenuW(menu, flags, i + 1, wide(text).as_ptr());
        }
        let mut at = POINT::default();
        GetCursorPos(&mut at);
        // Without this the menu stays open when you click elsewhere.
        SetForegroundWindow(window);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, 0, window, null());
        DestroyMenu(menu);
        (id as usize).checked_sub(1).and_then(|i| entries.get(i))
    };
    let Some(Entry::Button(choice, _) | Entry::Check(choice, _, _)) = chosen else {
        return;
    };
    match choice {
        Choice::Toggle => {
            with_tray(|tray| tray.run(App::toggle));
        }
        Choice::Test => {
            with_tray(|tray| tray.run(App::test));
        }
        Choice::Connect => match app::toggle_connection() {
            Ok(text) => tell(window, &text, MB_ICONINFORMATION),
            Err(text) => tell(window, &text, MB_ICONWARNING),
        },
        Choice::Autostart => {
            if !set_autostart(!autostart()) {
                tell(window, "Не удалось изменить автозапуск.", MB_ICONWARNING);
            }
        }
        Choice::Exit => unsafe {
            DestroyWindow(window);
        },
    }
}

/// The icon as Windows wants it, from the pixels that are the same everywhere.
fn create_icon(size: i32, view: app::View) -> HICON {
    // Red, green, blue, alpha → blue, green, red, alpha
    let mut pixels = icon::draw(size, view);
    pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
    let mask = vec![0u8; (size as usize).div_ceil(16) * 2 * size as usize];
    unsafe {
        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: CreateBitmap(size, size, 1, 1, mask.as_ptr().cast()),
            hbmColor: CreateBitmap(size, size, 1, 32, pixels.as_ptr().cast()),
        };
        let icon = CreateIconIndirect(&info);
        DeleteObject(info.hbmMask);
        DeleteObject(info.hbmColor);
        icon
    }
}

fn tell(window: HWND, text: &str, icon: MESSAGEBOX_STYLE) {
    unsafe { MessageBoxW(window, wide(text).as_ptr(), wide(TITLE).as_ptr(), icon | MB_SETFOREGROUND) };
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
