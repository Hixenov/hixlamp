//! The Caps Lock light on every connected keyboard that has one.
//! Windows keeps Caps Lock itself apart from its light, so typing isn't affected.

use std::ptr::{null, null_mut};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_ListW, CR_SUCCESS,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDP_BUTTON_CAPS, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData, HidD_GetPreparsedData,
    HidP_GetButtonCaps, HidP_GetCaps, HidP_Output,
};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::core::GUID;

const KEYBOARDS: GUID = GUID::from_u128(0x884b96c3_56ef_11d1_bc8c_00a0c91405dd);
const HID: &str = "{4d1e55b2-f16f-11cf-88cb-001111000030}";
const LED_USAGE_PAGE: u16 = 8;

const IOCTL_KEYBOARD_SET_INDICATORS: u32 = 0x000B_0008;
const IOCTL_KEYBOARD_QUERY_INDICATORS: u32 = 0x000B_0040;
const CAPS: u16 = 4;

/// KEYBOARD_INDICATOR_PARAMETERS
#[repr(C)]
#[derive(Default)]
struct Indicators {
    unit: u16,
    lights: u16,
}

pub struct Keyboard {
    pub path: String,
    device: HANDLE,
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.device) };
    }
}

impl Keyboard {
    /// Turns the Caps light on or off and leaves Num and Scroll as they are.
    /// Writes only when something changes. `false`: the keyboard is gone.
    pub fn set_caps_light(&self, on: bool) -> bool {
        let Some(lights) = self.lights() else {
            return false;
        };
        let wanted = if on { lights | CAPS } else { lights & !CAPS };
        wanted == lights || self.write(wanted)
    }

    pub fn lights(&self) -> Option<u16> {
        let (input, mut output, mut length) = (Indicators::default(), Indicators::default(), 0);
        let size = size_of::<Indicators>() as u32;
        let done = unsafe {
            DeviceIoControl(
                self.device,
                IOCTL_KEYBOARD_QUERY_INDICATORS,
                (&raw const input).cast(),
                size,
                (&raw mut output).cast(),
                size,
                &mut length,
                null_mut(),
            )
        };
        (done != 0).then_some(output.lights)
    }

    fn write(&self, lights: u16) -> bool {
        let (input, mut length) = (Indicators { unit: 0, lights }, 0);
        unsafe {
            DeviceIoControl(
                self.device,
                IOCTL_KEYBOARD_SET_INDICATORS,
                (&raw const input).cast(),
                size_of::<Indicators>() as u32,
                null_mut(),
                0,
                &mut length,
                null_mut(),
            ) != 0
        }
    }
}

/// Finds connected keyboards, keeping those that are already open.
pub fn refresh(keyboards: &mut Vec<Keyboard>) {
    let paths = paths();
    keyboards.retain(|keyboard| paths.contains(&keyboard.path));
    for path in paths {
        if keyboards.iter().any(|keyboard| keyboard.path == path) || !has_lights(&path) {
            continue;
        }
        if let Some(device) = open(&path) {
            keyboards.push(Keyboard { path, device });
        }
    }
}

fn paths() -> Vec<String> {
    unsafe {
        let mut length = 0;
        let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        if CM_Get_Device_Interface_List_SizeW(&mut length, &KEYBOARDS, null(), flags) != CR_SUCCESS {
            return Vec::new();
        }
        let mut list = vec![0u16; length as usize];
        if CM_Get_Device_Interface_ListW(&KEYBOARDS, null(), list.as_mut_ptr(), length, flags)
            != CR_SUCCESS
        {
            return Vec::new();
        }
        list.split(|c| *c == 0)
            .filter(|path| !path.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }
}

/// Opened without read or write access, which is all the lights need and all
/// that Windows allows for keyboards.
fn open(path: &str) -> Option<HANDLE> {
    let path: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
    let device =
        unsafe { CreateFileW(path.as_ptr(), 0, share, null(), OPEN_EXISTING, 0, null_mut()) };
    (device != INVALID_HANDLE_VALUE).then_some(device)
}

/// Mouse receivers and hotkey buttons also show up as keyboards. Those say
/// themselves that they have no lights. When in doubt, the answer is yes.
fn has_lights(path: &str) -> bool {
    let Some(end) = path.rfind('{') else {
        return true;
    };
    if !path.to_ascii_uppercase().starts_with(r"\\?\HID#") {
        return true;
    }
    let Some(device) = open(&format!("{}{HID}", &path[..end])) else {
        return true;
    };
    unsafe {
        let mut data = 0;
        let known = HidD_GetPreparsedData(device, &mut data);
        CloseHandle(device);
        if !known {
            return true;
        }
        let mut caps = HIDP_CAPS::default();
        let mut found = true;
        if HidP_GetCaps(data, &mut caps) == HIDP_STATUS_SUCCESS {
            let mut count = caps.NumberOutputButtonCaps;
            let mut buttons = vec![HIDP_BUTTON_CAPS::default(); count as usize];
            found = count > 0
                && HidP_GetButtonCaps(HidP_Output, buttons.as_mut_ptr(), &mut count, data)
                    == HIDP_STATUS_SUCCESS
                && buttons.iter().any(|button| button.UsagePage == LED_USAGE_PAGE);
        }
        HidD_FreePreparsedData(data);
        found
    }
}
