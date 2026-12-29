//! The tray icon: a key with a lamp on it, drawn in code.

use crate::app::View;
use crate::session::Signal;

type Color = [f32; 3];

const KEY: Color = [59.0, 66.0, 82.0];
const EDGE: Color = [129.0, 140.0, 160.0];
const OFF: Color = [148.0, 156.0, 172.0];
const WORKING: Color = [94.0, 234.0, 160.0];
const NEEDS_YOU: Color = [255.0, 184.0, 77.0];

/// Red, green, blue, alpha for each pixel. Switched off, only the outline.
pub fn draw(size: i32, view: View) -> Vec<u8> {
    let lamp = view.enabled.then_some(match view.status {
        Signal::Idle => OFF,
        Signal::Working => WORKING,
        Signal::Finished | Signal::Asking => NEEDS_YOU,
    });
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
            pixels.extend([r, g, b, (alpha * 255.0) as u8]);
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
            let pixels = draw(size, View { enabled: true, status: Signal::Working });
            let at = |x: i32, y: i32| &pixels[((y * size + x) * 4) as usize..][..4];
            assert_eq!(at(size / 2, size / 2), [94, 234, 160, 255]);
            assert_eq!(at(0, 0)[3], 0);
            let off = draw(size, View { enabled: false, status: Signal::Working });
            assert_eq!(off[((size / 2 * size + size / 2) * 4 + 3) as usize], 0);
        }
    }
}
