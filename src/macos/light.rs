//! The Caps Lock light of every keyboard. The keyboard driver of macOS has a
//! switch for the light alone: on, off, or following Caps Lock. Nothing here
//! reads keys, so no permission is needed.
//!
//! The switch is not documented, but Apple publishes the driver: look for
//! kIOHIDServiceCapsLockLEDKey in IOHIDKeyboardFilter.mm of IOHIDFamily. It
//! stays as it was left, even after the program that set it has crashed.

use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

const SWITCH: &str = "HIDCapsLockLED";
const RESCAN: Duration = Duration::from_secs(5);

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOHIDEventSystemClientCreateWithType(
        allocator: *const c_void,
        kind: u32,
        attributes: *const c_void,
    ) -> *mut CFType;
    fn IOHIDEventSystemClientCopyServices(client: &CFType) -> *mut CFArray;
    fn IOHIDServiceClientConformsTo(service: *const c_void, page: u32, usage: u32) -> u8;
    fn IOHIDServiceClientSetProperty(service: *const c_void, key: &CFString, value: &CFString) -> u8;
    fn IOHIDServiceClientCopyProperty(service: *const c_void, key: &CFString) -> *mut CFType;
}

/// Everything that calls itself a keyboard, some of it without a light.
struct Keyboards {
    services: CFRetained<CFArray>,
    // The services belong to it
    _client: CFRetained<CFType>,
}

impl Keyboards {
    fn find() -> Option<Self> {
        // Gets no events. The documented kind of client doesn't reach the switch.
        const PASSIVE: u32 = 2;
        unsafe {
            let client = IOHIDEventSystemClientCreateWithType(std::ptr::null(), PASSIVE, std::ptr::null());
            let client = CFRetained::from_raw(NonNull::new(client)?);
            let services = NonNull::new(IOHIDEventSystemClientCopyServices(&client))?;
            Some(Keyboards { services: CFRetained::from_raw(services), _client: client })
        }
    }

    fn each(&self) -> impl Iterator<Item = *const c_void> {
        const GENERIC_DESKTOP: u32 = 1;
        const KEYBOARD: u32 = 6;
        (0..self.services.count())
            .map(|i| unsafe { self.services.value_at_index(i) })
            .filter(|service| unsafe { IOHIDServiceClientConformsTo(*service, GENERIC_DESKTOP, KEYBOARD) != 0 })
    }

    /// Returns how many keyboards took it.
    fn set(&self, value: &str) -> usize {
        let (key, value) = (CFString::from_str(SWITCH), CFString::from_str(value));
        let set = |service: &_| unsafe { IOHIDServiceClientSetProperty(*service, &key, &value) != 0 };
        self.each().filter(set).count()
    }
}

#[derive(Default)]
pub struct Lights {
    keyboards: Option<Keyboards>,
    scanned: Option<Instant>,
    shown: Option<bool>,
    /// How many keyboards took the last change.
    pub taken: usize,
}

impl Lights {
    pub fn show(&mut self, on: bool) {
        let now = Instant::now();
        if self.scanned.is_none_or(|scanned| now - scanned >= RESCAN) {
            // A keyboard may have been plugged in
            self.scanned = Some(now);
            self.keyboards = Keyboards::find();
            self.shown = None;
        }
        if self.shown != Some(on)
            && let Some(keyboards) = &self.keyboards
        {
            self.taken = keyboards.set(if on { "On" } else { "Off" });
            self.shown = Some(on);
        }
    }

    /// The lights follow Caps Lock again.
    pub fn release(&mut self) {
        *self = Lights::default();
        if let Some(keyboards) = Keyboards::find() {
            keyboards.set("Auto");
        }
    }
}

/// For each keyboard whether its light is on, `None` if it doesn't tell.
pub fn read() -> Vec<Option<bool>> {
    let Some(keyboards) = Keyboards::find() else {
        return Vec::new();
    };
    let key = CFString::from_str(SWITCH);
    let read = |service| {
        let value = unsafe { CFRetained::from_raw(NonNull::new(IOHIDServiceClientCopyProperty(service, &key))?) };
        Some(value.downcast_ref::<CFString>()?.to_string() == "On")
    };
    keyboards.each().map(read).collect()
}
