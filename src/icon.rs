//! The tray icon: a key with a lamp on it, drawn in code.

use crate::session::Signal;
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

type Color = [f32; 3];

const KEY: Color = [59.0, 66.0, 82.0];
const EDGE: Color = [129.0, 140.0, 160.0];
const OFF: Color = [148.0, 156.0, 172.0];
const WORKING: Color = [94.0, 234.0, 160.0];
const NEEDS_YOU: Color = [255.0, 184.0, 77.0];

pub fn create(size: i32, enabled: bool, signal: Signal) -> HICON {
    let lamp = match (enabled, signal) {
        (false, _) => None,
        (true, Signal::Idle) => Some(OFF),
        (true, Signal::Working) => Some(WORKING),
        (true, Signal::Finished | Signal::Asking) => Some(NEEDS_YOU),
    };
    let pixels = draw(size, lamp);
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
        if icon.is_null() { null_mut() } else { icon }
    }
}

/// Blue, green, red, alpha for each pixel. Without a lamp, only the outline.
fn draw(size: i32, lamp: Option<Color>) -> Vec<u8> {
    let unit = size as f32 / 16.0;
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5 - size as f32 / 2.0, y as f32 + 0.5 - size as f32 / 2.0);
            // Distance to a rounded square, then to the lamp in its middle.
            let (half, round) = (7.0 * unit, 3.0 * unit);
            let (dx, dy) = ((px.abs() - half + round).max(0.0), (py.abs() - half + round).max(0.0));
            let square = dx.hypot(dy) - round;
            let circle = px.hypot(py) - 3.2 * unit;
            let cover = |distance: f32| (0.5 - distance).clamp(0.0, 1.0);

            let inside = cover(square + 1.2 * unit);
            let mut color = mix(EDGE, KEY, inside);
            let mut alpha = cover(square);
            match lamp {
                Some(lamp) => color = mix(color, lamp, cover(circle)),
                None => alpha *= 1.0 - inside,
            }
            let [r, g, b] = color.map(|c| c as u8);
            pixels.extend([b, g, r, (alpha * 255.0) as u8]);
        }
    }
    pixels
}

fn mix(from: Color, to: Color, part: f32) -> Color {
    std::array::from_fn(|i| from[i] + (to[i] - from[i]) * part)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lamp_is_in_the_middle_and_the_corners_are_clear() {
        for size in [16, 20, 24, 32, 48] {
            let pixels = draw(size, Some(WORKING));
            let at = |x: i32, y: i32| &pixels[((y * size + x) * 4) as usize..][..4];
            assert_eq!(at(size / 2, size / 2), [160, 234, 94, 255]);
            assert_eq!(at(0, 0)[3], 0);
            assert_eq!(draw(size, None)[((size / 2 * size + size / 2) * 4 + 3) as usize], 0);
        }
    }
}
