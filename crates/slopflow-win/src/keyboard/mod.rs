//! Windows keyboard utilities for push-to-talk (work package P1-A).
//!
//! Nothing here runs at import time. Tests never install hooks or inject keys; the few tests
//! that would are `#[ignore]`d.

mod hook;
mod repeat;
mod session;
mod watchdog;

pub use hook::{KeyboardHook, PttCallback};
pub use repeat::RepeatTracker;
pub use session::SessionWatcher;
pub use watchdog::{KeyProbe, Watchdog};

use slopflow_core::contracts::{Millis, SLOPFLOW_INJECTED_TAG};
use std::sync::OnceLock;
use std::time::Instant;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT,
    KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CAPITAL,
};

/// Milliseconds on a process-wide monotonic clock. All `PttInput::t` values produced by this
/// module use it, so the hook, watchdog and session watcher share one timeline.
pub fn monotonic_ms() -> Millis {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as Millis
}

/// High bit of a `GetAsyncKeyState` / `GetKeyState` result = currently down.
pub fn state_is_down(state: i16) -> bool {
    (state as u16) & 0x8000 != 0
}

/// Low bit of a `GetKeyState` result = toggled on.
pub fn state_is_toggled(state: i16) -> bool {
    state & 1 != 0
}

/// Is the key physically down right now (independent of the message queue)? Blind to a key
/// that a low-level hook swallows — use `KeyboardHook::physically_down` for the PTT key.
pub fn is_key_physically_down(vk: u32) -> bool {
    // SAFETY: plain query call, no pointers.
    state_is_down(unsafe { GetAsyncKeyState(vk as i32) })
}

/// Current real Caps Lock toggle state (LED on).
pub fn caps_lock_toggled() -> bool {
    // SAFETY: plain query call, no pointers.
    state_is_toggled(unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) })
}

fn caps_input(flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(VK_CAPITAL.0),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: SLOPFLOW_INJECTED_TAG,
            },
        },
    }
}

/// Toggle the real Caps Lock via a tagged down+up so our own hook passes it through.
/// Returns `true` if both events were queued.
pub fn inject_caps_toggle() -> bool {
    let inputs = [
        caps_input(KEYBD_EVENT_FLAGS(0)),
        caps_input(KEYEVENTF_KEYUP),
    ];
    // SAFETY: `inputs` is a valid slice of fully-initialised INPUT structs and the size
    // argument is the size of one element.
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_bits() {
        assert!(state_is_down(i16::MIN)); // 0x8000
        assert!(state_is_down(-32767)); // 0x8001: down + toggled
        assert!(!state_is_down(1));
        assert!(!state_is_down(0));
        assert!(state_is_toggled(1));
        assert!(state_is_toggled(-32767));
        assert!(!state_is_toggled(i16::MIN));
    }

    #[test]
    fn monotonic_clock_never_goes_backwards() {
        let a = monotonic_ms();
        let b = monotonic_ms();
        assert!(b >= a);
    }

    #[test]
    fn caps_input_is_tagged() {
        let i = caps_input(KEYBD_EVENT_FLAGS(0));
        // SAFETY: we just built the keyboard variant of the union.
        let ki = unsafe { i.Anonymous.ki };
        assert_eq!(ki.dwExtraInfo, SLOPFLOW_INJECTED_TAG);
        assert_eq!(ki.wVk.0, 0x14);
    }

    #[test]
    fn read_only_queries_do_not_panic() {
        let _ = is_key_physically_down(0x14);
        let _ = caps_lock_toggled();
    }

    /// Would toggle the user's real Caps Lock twice. Run manually only.
    #[test]
    #[ignore = "injects real keystrokes into the live keyboard"]
    fn inject_toggle_changes_state() {
        let before = caps_lock_toggled();
        assert!(inject_caps_toggle());
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_ne!(before, caps_lock_toggled());
        assert!(inject_caps_toggle());
    }
}
