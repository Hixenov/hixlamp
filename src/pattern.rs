//! How the light blinks.

use crate::session::Signal;

const SLOW: u64 = 700;
const FLASH: u64 = 150;
const PAUSE: u64 = 2000;
/// Two flashes with a gap between them, then the pause.
const DOUBLE: u64 = 3 * FLASH + PAUSE;

/// Whether the light is on `ms` milliseconds into the signal. With Caps Lock
/// really on, the pattern is turned around: lit, with short gaps.
pub fn lit(signal: Signal, ms: u64, caps: bool) -> bool {
    let on = match signal {
        Signal::Idle | Signal::Working => false,
        Signal::Asking => ms % (2 * SLOW) < SLOW,
        Signal::Finished => matches!(ms % DOUBLE / FLASH, 0 | 2),
    };
    on != caps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_and_working_show_the_real_caps_lock() {
        for signal in [Signal::Idle, Signal::Working] {
            assert!((0..5000).all(|ms| !lit(signal, ms, false) && lit(signal, ms, true)));
        }
    }

    #[test]
    fn asking_blinks_slowly() {
        let at = |ms| lit(Signal::Asking, ms, false);
        assert!(at(0) && at(699) && !at(700) && !at(1399) && at(1400));
    }

    #[test]
    fn finished_flashes_twice_then_rests() {
        let at = |ms| lit(Signal::Finished, ms, false);
        assert!(at(0) && !at(150) && at(300) && !at(450));
        assert!((450..2450).all(|ms| !at(ms)));
        assert!(at(2450));
    }

    #[test]
    fn caps_lock_turns_the_pattern_around() {
        for ms in 0..5000 {
            assert_ne!(lit(Signal::Finished, ms, true), lit(Signal::Finished, ms, false));
        }
    }
}
