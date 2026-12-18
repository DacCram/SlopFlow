//! "Is the PTT key still physically held?" from the hook's own auto-repeat stream.
//!
//! Once our `WH_KEYBOARD_LL` hook swallows Caps Lock, `GetAsyncKeyState` and Raw Input never
//! see it go down (measured on the target PC, docs/DECISIONS.md D-08), so the stuck-key
//! watchdog cannot ask the OS. It asks this tracker instead: while a key is held, Windows
//! repeats its key-down after the typematic delay and then every repeat period, and the hook
//! sees every repeat. A held key whose repeats stop has been released (its key-up was lost).
//!
//! The tracker only claims "released" on positive evidence, and errs heavily towards "still
//! held" (a late stop costs a second; an early stop cuts the user off mid-sentence):
//! * repeats were seen in this hold and none arrived for `period + margin`, or
//! * this keyboard has auto-repeated the key in an earlier hold (so repeats are known to
//!   work) and no repeat arrived within `delay + margin` of the press.
//!
//! `margin` is large (1.5 s) on purpose. Bluetooth keyboards (the target PC's AULA F75) batch
//! and delay HID reports, so repeat gaps of several hundred ms occur mid-hold; with the old
//! 250 ms margin such a gap plus three watchdog ticks synthesized a stop mid-sentence.
//!
//! Pressing any other key moves auto-repeat to that key (Windows repeats only the most recent
//! key-down), so after that the tracker stops judging the hold and the machine falls back to
//! the real key-up and `max_hold_ms`.

use slopflow_core::contracts::Millis;

/// Extra slack on top of the typematic timing before repeats are considered stopped. The
/// PTT machine additionally needs `watchdog_release_ticks` consecutive "up" samples.
pub const DEFAULT_MARGIN_MS: Millis = 1500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepeatTracker {
    delay_ms: Millis,
    period_ms: Millis,
    margin_ms: Millis,
    held: bool,
    press_t: Millis,
    last_down_t: Millis,
    repeats_this_hold: u32,
    interrupted: bool,
    /// Auto-repeat of the PTT key has been observed at least once in this process.
    repeat_supported: bool,
}

impl RepeatTracker {
    pub fn new(delay_ms: Millis, period_ms: Millis, margin_ms: Millis) -> Self {
        RepeatTracker {
            delay_ms,
            period_ms,
            margin_ms,
            held: false,
            press_t: 0,
            last_down_t: 0,
            repeats_this_hold: 0,
            interrupted: false,
            repeat_supported: false,
        }
    }

    /// Typematic delay and period from the user's keyboard settings.
    #[cfg(windows)]
    pub fn from_system() -> Self {
        let (delay_idx, speed_idx) = system_typematic();
        RepeatTracker::new(
            typematic_delay_ms(delay_idx),
            typematic_period_ms(speed_idx),
            DEFAULT_MARGIN_MS,
        )
    }

    /// Non-injected key-down of the PTT key (first press or auto-repeat).
    pub fn on_ptt_down(&mut self, t: Millis) {
        if self.held {
            self.repeats_this_hold += 1;
            self.repeat_supported = true;
        } else {
            self.held = true;
            self.press_t = t;
            self.repeats_this_hold = 0;
            self.interrupted = false;
        }
        self.last_down_t = t;
    }

    /// Non-injected key-up of the PTT key.
    pub fn on_ptt_up(&mut self) {
        self.held = false;
    }

    /// Non-injected key-down of any other key (modifiers included: they take over repeat too).
    pub fn on_other_key_down(&mut self) {
        if self.held {
            self.interrupted = true;
        }
    }

    /// Best estimate of whether the PTT key is physically down at `now`. Defaults to `true`
    /// whenever there is no evidence, so it can never cut a genuine hold short.
    pub fn physically_down(&self, now: Millis) -> bool {
        if !self.held {
            return false;
        }
        if self.interrupted {
            return true;
        }
        let since_last = now.saturating_sub(self.last_down_t);
        if self.repeats_this_hold > 0 {
            return since_last <= self.period_ms + self.margin_ms;
        }
        if self.repeat_supported {
            return since_last <= self.delay_ms + self.margin_ms;
        }
        true
    }
}

/// `SPI_GETKEYBOARDDELAY` index 0..=3 → 250..=1000 ms.
pub fn typematic_delay_ms(index: u32) -> Millis {
    250 * (Millis::from(index.min(3)) + 1)
}

/// `SPI_GETKEYBOARDSPEED` index 0..=31 → about 2.5..=30 repeats/s, as a period in ms.
pub fn typematic_period_ms(index: u32) -> Millis {
    let hz = 2.5 + f64::from(index.min(31)) * (27.5 / 31.0);
    (1000.0 / hz).ceil() as Millis
}

#[cfg(windows)]
fn system_typematic() -> (u32, u32) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETKEYBOARDDELAY, SPI_GETKEYBOARDSPEED,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut delay: u32 = 1;
    let mut speed: u32 = 31;
    // SAFETY: both queries write one u32 through the provided pointer.
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETKEYBOARDDELAY,
            0,
            Some(&mut delay as *mut u32 as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let _ = SystemParametersInfoW(
            SPI_GETKEYBOARDSPEED,
            0,
            Some(&mut speed as *mut u32 as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    (delay, speed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracker() -> RepeatTracker {
        // Windows defaults: delay index 1 (500 ms), speed 31 (~33 ms).
        RepeatTracker::new(500, 34, DEFAULT_MARGIN_MS)
    }

    #[test]
    fn typematic_tables() {
        assert_eq!(typematic_delay_ms(0), 250);
        assert_eq!(typematic_delay_ms(1), 500);
        assert_eq!(typematic_delay_ms(3), 1000);
        assert_eq!(typematic_delay_ms(9), 1000);
        assert_eq!(typematic_period_ms(0), 400);
        assert_eq!(typematic_period_ms(31), 34);
    }

    #[test]
    fn not_held_is_up() {
        assert!(!tracker().physically_down(1_000));
    }

    #[test]
    fn first_hold_without_repeats_is_never_judged() {
        let mut r = tracker();
        r.on_ptt_down(0);
        assert!(r.physically_down(60_000));
    }

    #[test]
    fn repeating_hold_is_down_and_stopped_repeats_mean_up() {
        let mut r = tracker();
        r.on_ptt_down(0);
        r.on_ptt_down(500);
        r.on_ptt_down(534);
        assert!(r.physically_down(534 + 34 + 1500));
        assert!(!r.physically_down(534 + 34 + 1501));
    }

    #[test]
    fn once_repeats_are_known_a_silent_initial_delay_means_up() {
        let mut r = tracker();
        r.on_ptt_down(0);
        r.on_ptt_down(500); // repeat seen: keyboard repeats Caps Lock
        r.on_ptt_up();
        r.on_ptt_down(10_000);
        assert!(r.physically_down(10_000 + 500 + 1500));
        assert!(!r.physically_down(10_000 + 500 + 1501));
    }

    #[test]
    fn another_key_hands_judgement_back_to_key_up() {
        let mut r = tracker();
        r.on_ptt_down(0);
        r.on_ptt_down(500);
        r.on_other_key_down();
        assert!(r.physically_down(60_000));
        r.on_ptt_up();
        assert!(!r.physically_down(60_001));
    }

    #[test]
    fn interruption_resets_on_next_press() {
        let mut r = tracker();
        r.on_ptt_down(0);
        r.on_ptt_down(500);
        r.on_other_key_down();
        r.on_ptt_up();
        r.on_ptt_down(5_000);
        r.on_ptt_down(5_500);
        assert!(!r.physically_down(5_500 + 34 + 1501));
    }

    #[test]
    fn other_key_while_idle_is_ignored() {
        let mut r = tracker();
        r.on_other_key_down();
        r.on_ptt_down(0);
        r.on_ptt_down(500);
        assert!(!r.physically_down(500 + 34 + 1501));
    }

    // ---- early-cutoff regressions ----

    #[test]
    fn bluetooth_gap_mid_hold_is_not_a_release() {
        // Old margin (250 ms) declared "up" after ~284 ms of silence.
        let mut r = tracker();
        r.on_ptt_down(0);
        r.on_ptt_down(500);
        r.on_ptt_down(534);
        for gap in [300, 600, 1000, 1500] {
            assert!(r.physically_down(534 + gap), "gap {gap}");
        }
    }

    #[test]
    fn late_first_repeat_after_known_support_is_not_a_release() {
        // Bluetooth delays the first repeat well past the typematic delay.
        let mut r = tracker();
        r.on_ptt_down(0);
        r.on_ptt_down(500);
        r.on_ptt_up();
        r.on_ptt_down(10_000);
        assert!(r.physically_down(10_000 + 1200));
    }

    #[test]
    fn modifier_or_key_down_mid_hold_never_infers_release() {
        // Windows moves auto-repeat to the newest key, so the Caps repeats stop for good.
        let mut r = tracker();
        r.on_ptt_down(0);
        r.on_ptt_down(500);
        r.on_ptt_down(534);
        r.on_other_key_down();
        assert!(r.physically_down(534 + 5_000));
        assert!(r.physically_down(534 + 120_000));
    }

    #[test]
    fn other_key_before_first_repeat_never_infers_release() {
        let mut r = tracker();
        r.on_ptt_down(0);
        r.on_ptt_up();
        r.on_ptt_down(1_000);
        r.on_ptt_down(1_500); // repeat support known
        r.on_ptt_up();
        r.on_ptt_down(20_000);
        r.on_other_key_down(); // typed during the typematic delay
        assert!(r.physically_down(20_000 + 10_000));
    }

    #[test]
    fn real_key_up_still_ends_the_hold_immediately() {
        let mut r = tracker();
        r.on_ptt_down(0);
        r.on_ptt_down(500);
        r.on_other_key_down();
        r.on_ptt_up();
        assert!(!r.physically_down(501));
    }

    #[test]
    fn lost_key_up_is_still_detected_after_long_silence() {
        let mut r = tracker();
        r.on_ptt_down(0);
        r.on_ptt_down(500);
        r.on_ptt_down(534);
        assert!(!r.physically_down(534 + 34 + 1501));
    }
}
