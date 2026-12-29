//! macOS: an icon in the menu bar, and lights that need no permissions.

mod light;
mod process;

pub use crate::unix::{acknowledge_running, quit_running};
pub use process::callers;

use crate::app::{self, AWAY, App, CAPS, Choice, Desktop, Entry, TITLE, View};
use crate::icon;
use crate::session::Session;
use crate::unix::Running;
use light::Lights;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSApplication, NSApplicationActivationPolicy, NSBitmapImageRep, NSControlStateValueOn,
    NSDeviceRGBColorSpace, NSImage, NSMenu, NSMenuDelegate, NSMenuItem, NSSquareStatusItemLength, NSStatusBar,
    NSStatusItem, NSWorkspace,
};
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSTimer};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceFlagsState(source: i32) -> u64;
    fn CGEventSourceSecondsSinceLastEventType(source: i32, event: u32) -> f64;
}

/// The state of the keyboards and mice themselves.
const HARDWARE: i32 = 1;

struct Mac {
    lights: Lights,
}

impl Desktop for Mac {
    fn in_front(&self) -> Option<u32> {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        app.processIdentifier().try_into().ok()
    }

    fn is_away(&self) -> bool {
        const ANY_EVENT: u32 = !0;
        let still = unsafe { CGEventSourceSecondsSinceLastEventType(HARDWARE, ANY_EVENT) };
        still > AWAY.as_secs_f64()
    }

    fn is_alive(&self, session: &Session) -> bool {
        session.agent.as_ref().is_some_and(process::is_alive)
    }

    fn lock_keys(&mut self) -> u16 {
        const CAPS_LOCK: u64 = 0x1_0000;
        if unsafe { CGEventSourceFlagsState(HARDWARE) } & CAPS_LOCK != 0 { CAPS } else { 0 }
    }

    fn show(&mut self, lights: u16) {
        self.lights.show(lights & CAPS != 0);
    }

    fn release(&mut self, _: u16) {
        self.lights.release();
    }
}

const CHOICES: [Choice; 5] =
    [Choice::Toggle, Choice::Test, Choice::Connect, Choice::Autostart, Choice::Exit];

struct Ivars {
    app: RefCell<App<Mac>>,
    running: Running,
    item: Retained<NSStatusItem>,
    drawn: Cell<Option<View>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Controller;

    unsafe impl NSObjectProtocol for Controller {}

    unsafe impl NSMenuDelegate for Controller {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            self.fill(menu);
        }
    }

    impl Controller {
        #[unsafe(method(tick:))]
        fn tick(&self, _timer: &NSTimer) {
            self.step(None);
            self.schedule();
        }

        #[unsafe(method(choose:))]
        fn choose(&self, item: &NSMenuItem) {
            self.step(CHOICES.get(item.tag() as usize).copied());
        }
    }
);

impl Controller {
    fn step(&self, choice: Option<Choice>) {
        let now = Instant::now();
        let ivars = self.ivars();
        // These show a message, and the light goes on meanwhile
        match choice {
            Some(Choice::Connect) => {
                return self.tell(&app::toggle_connection().unwrap_or_else(|error| error));
            }
            Some(Choice::Autostart) => {
                if set_autostart(!autostart()).is_err() {
                    self.tell("Не удалось изменить автозапуск.");
                }
                return;
            }
            _ => {}
        }
        let mut app = ivars.app.borrow_mut();
        match choice {
            Some(Choice::Toggle) => app.toggle(now),
            Some(Choice::Test) => app.test(now),
            None if SEEN.swap(false, Ordering::Relaxed) || ivars.running.is_seen() => app.acknowledge(now),
            _ => app.tick(now),
        }
        if choice == Some(Choice::Exit) || ivars.running.should_stop() {
            app.release();
            std::process::exit(0);
        }
        let view = app.view();
        drop(app);
        if ivars.drawn.replace(Some(view)) != Some(view)
            && let Some(button) = ivars.item.button(self.mtm())
        {
            button.setImage(picture(view).as_deref());
            button.setToolTip(Some(&NSString::from_str(view.tooltip())));
        }
    }

    fn schedule(&self) {
        let pace = self.ivars().app.borrow().pace().as_secs_f64();
        unsafe {
            let timer =
                NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(pace, self, sel!(tick:), None, false);
            // Also while the menu or a message is open
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
        }
    }

    fn fill(&self, menu: &NSMenu) {
        let mtm = self.mtm();
        menu.removeAllItems();
        let view = self.ivars().app.borrow().view();
        for entry in view.menu("⌃⌥L: прекратить мигание", autostart()) {
            let (choice, text, checked) = match entry {
                Entry::Separator => {
                    menu.addItem(&NSMenuItem::separatorItem(mtm));
                    continue;
                }
                Entry::Note(text) => (None, text, false),
                Entry::Button(choice, text) => (Some(choice), text, false),
                Entry::Check(choice, text, checked) => (Some(choice), text, checked),
            };
            let item = unsafe {
                let action = choice.map(|_| sel!(choose:));
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(text),
                    action,
                    &NSString::new(),
                )
            };
            item.setEnabled(choice.is_some());
            if let Some(place) = CHOICES.iter().position(|c| Some(*c) == choice) {
                item.setTag(place as isize);
                unsafe { item.setTarget(Some(self)) };
            }
            if checked {
                item.setState(NSControlStateValueOn);
            }
            menu.addItem(&item);
        }
    }

    fn tell(&self, text: &str) {
        let mtm = self.mtm();
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&NSString::from_str(TITLE));
        alert.setInformativeText(&NSString::from_str(text));
        alert.runModal();
    }
}

fn picture(view: View) -> Option<Retained<NSImage>> {
    const SIZE: isize = 36;
    let mut pixels = icon::draw(SIZE as i32, view);
    // macOS wants the colours multiplied by alpha
    for [r, g, b, a] in pixels.as_chunks_mut::<4>().0 {
        for color in [r, g, b] {
            *color = (u16::from(*color) * u16::from(*a) / 255) as u8;
        }
    }
    unsafe {
        let bitmap = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(), std::ptr::null_mut(), SIZE, SIZE, 8, 4, true, false, NSDeviceRGBColorSpace, SIZE * 4, 32,
        )?;
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bitmap.bitmapData(), pixels.len());
        let image = NSImage::initWithSize(NSImage::alloc(), NSSize::new(18.0, 18.0));
        image.addRepresentation(&bitmap);
        Some(image)
    }
}

pub fn run() {
    let Some(running) = Running::new() else { return };
    let Some(mtm) = MainThreadMarker::new() else { return };
    let application = NSApplication::sharedApplication(mtm);
    // No icon in the Dock
    application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let mut app = App::new(Mac { lights: Lights::default() });
    // A copy that crashed may have left the light on
    app.release();
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength);
    let menu = NSMenu::new(mtm);
    menu.setAutoenablesItems(false);
    item.setMenu(Some(&menu));
    let ivars = Ivars { app: RefCell::new(app), running, item, drawn: Cell::new(None) };
    let controller = Controller::alloc(mtm).set_ivars(ivars);
    let controller: Retained<Controller> = unsafe { msg_send![super(controller), init] };
    menu.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
    listen_for_shortcut();
    controller.step(None);
    controller.schedule();
    application.run();
}

/// Set by the shortcut, taken by the next step.
static SEEN: AtomicBool = AtomicBool::new(false);

#[repr(C)]
struct EventType {
    class: u32,
    kind: u32,
}

#[repr(C)]
struct HotKeyId {
    signature: u32,
    id: u32,
}

type Handler = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(
        target: *mut c_void,
        handler: Handler,
        count: usize,
        types: *const EventType,
        data: *mut c_void,
        handle: *mut *mut c_void,
    ) -> i32;
    fn RegisterEventHotKey(
        key: u32,
        modifiers: u32,
        id: HotKeyId,
        target: *mut c_void,
        options: u32,
        handle: *mut *mut c_void,
    ) -> i32;
}

/// Control-Option-L. Only this one combination reaches the program.
fn listen_for_shortcut() {
    unsafe extern "C" fn pressed(_: *mut c_void, _: *mut c_void, _: *mut c_void) -> i32 {
        SEEN.store(true, Ordering::Relaxed);
        0
    }
    const L: u32 = 0x25;
    const OPTION: u32 = 0x0800;
    const CONTROL: u32 = 0x1000;
    let pressing = EventType { class: u32::from_be_bytes(*b"keyb"), kind: 5 };
    let id = HotKeyId { signature: u32::from_be_bytes(*b"HixL"), id: 1 };
    let mut handle = std::ptr::null_mut();
    unsafe {
        let target = GetApplicationEventTarget();
        InstallEventHandler(target, pressed, 1, &pressing, std::ptr::null_mut(), &mut handle);
        if RegisterEventHotKey(L, CONTROL | OPTION, id, target, 0, &mut handle) != 0 {
            eprintln!("hixlamp: Control-Option-L is taken by another program");
        }
    }
}

/// Prints what the program can see, for finding out why something is off.
pub fn print_status() {
    let mut mac = Mac { lights: Lights::default() };
    println!("front: {:?}, locks: {}, away: {}", mac.in_front(), mac.lock_keys(), mac.is_away());
    println!("caps lights: {:?}", light::read());
}

/// Switches the light on for two seconds and back, telling what it reads.
pub fn try_light() {
    let mut lights = Lights::default();
    for on in [true, false, true] {
        lights.show(on);
        std::thread::sleep(Duration::from_millis(700));
        println!("asked for {on}: {:?}, taken by {}", light::read(), lights.taken);
    }
    lights.release();
    std::thread::sleep(Duration::from_millis(300));
    println!("released: {:?}", light::read());
}

fn autostart_file() -> Option<PathBuf> {
    Some(std::env::home_dir()?.join("Library/LaunchAgents/io.github.hixenov.hixlamp.plist"))
}

fn autostart() -> bool {
    autostart_file().is_some_and(|file| file.exists())
}

/// Takes effect at the next login.
fn set_autostart(on: bool) -> std::io::Result<()> {
    let file = autostart_file().ok_or(std::io::ErrorKind::NotFound)?;
    if !on {
        return fs::remove_file(file);
    }
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let program = std::env::current_exe()?.display().to_string();
    let program = program.replace('&', "&amp;").replace('<', "&lt;");
    let text = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>io.github.hixenov.hixlamp</string>
    <key>ProgramArguments</key>
    <array>
        <string>{program}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#
    );
    fs::write(file, text)
}
