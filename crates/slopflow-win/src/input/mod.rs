//! Paste chords and Unicode typing via `SendInput` (work package P1-D).
//!
//! Every injected event carries `dwExtraInfo = SLOPFLOW_INJECTED_TAG` so SlopFlow's own
//! keyboard hook recognises and ignores it. Tests that would really send keys are `#[ignore]`.

use slopflow_core::contracts::{PasteMethod, SLOPFLOW_INJECTED_TAG};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_CONTROL, VK_INSERT, VK_RETURN, VK_SHIFT, VK_TAB,
};

/// One key transition in a chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyStep {
    pub vk: u16,
    pub up: bool,
}

const VK_V: u16 = 0x56;

fn chord(mods: &[u16], key: u16) -> Vec<KeyStep> {
    let mut v: Vec<KeyStep> = mods.iter().map(|&vk| KeyStep { vk, up: false }).collect();
    v.push(KeyStep { vk: key, up: false });
    v.push(KeyStep { vk: key, up: true });
    v.extend(mods.iter().rev().map(|&vk| KeyStep { vk, up: true }));
    v
}

/// The key sequence for a paste method, or `None` for methods that are not a chord
/// (`UiaValue`, `UnicodeTyping`).
pub fn chord_sequence(method: PasteMethod) -> Option<Vec<KeyStep>> {
    match method {
        PasteMethod::CtrlV => Some(chord(&[VK_CONTROL.0], VK_V)),
        PasteMethod::CtrlShiftV => Some(chord(&[VK_CONTROL.0, VK_SHIFT.0], VK_V)),
        PasteMethod::ShiftInsert => Some(chord(&[VK_SHIFT.0], VK_INSERT.0)),
        PasteMethod::UiaValue | PasteMethod::UnicodeTyping => None,
    }
}

fn key_input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: SLOPFLOW_INJECTED_TAG,
            },
        },
    }
}

fn send(inputs: &[INPUT]) -> bool {
    if inputs.is_empty() {
        return true;
    }
    // SAFETY: `inputs` is a valid slice of fully initialised INPUT structs; the size argument
    // is the size of one element.
    let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

/// Send the paste chord for `method`. Returns `false` if the method is not a chord or Windows
/// did not accept every event (e.g. blocked by UIPI).
pub fn send_paste_chord(method: PasteMethod) -> bool {
    match chord_sequence(method) {
        Some(seq) => send_steps(&seq),
        None => false,
    }
}

const VK_Z: u16 = 0x5A;
const VK_BACK: u16 = 0x08;

/// Ctrl+Z, for the "undo that" spoken command.
pub fn undo_sequence() -> Vec<KeyStep> {
    chord(&[VK_CONTROL.0], VK_Z)
}

/// `count` Backspace presses, for "scratch that" (removing the previous dictation).
pub fn backspace_sequence(count: usize) -> Vec<KeyStep> {
    (0..count)
        .flat_map(|_| {
            [
                KeyStep {
                    vk: VK_BACK,
                    up: false,
                },
                KeyStep {
                    vk: VK_BACK,
                    up: true,
                },
            ]
        })
        .collect()
}

/// Send a key sequence built by this module. Returns `false` if Windows did not accept
/// every event (e.g. blocked by UIPI).
pub fn send_steps(steps: &[KeyStep]) -> bool {
    let inputs: Vec<INPUT> = steps
        .iter()
        .map(|s| {
            key_input(
                s.vk,
                0,
                if s.up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
            )
        })
        .collect();
    send(&inputs)
}

/// One unit of Unicode typing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeUnit {
    /// A UTF-16 code unit sent with `KEYEVENTF_UNICODE`.
    Unit(u16),
    /// A real virtual key (Enter / Tab), so line breaks behave in every control.
    Vk(u16),
}

/// Plan the typing of `text`: UTF-16 units (surrogate pairs stay as two units), with newlines
/// and tabs mapped to real keys (`\r\n` counts as one Enter).
pub fn typing_plan(text: &str) -> Vec<TypeUnit> {
    let mut out = Vec::with_capacity(text.len());
    let mut prev_cr = false;
    for ch in text.chars() {
        match ch {
            '\r' => {
                out.push(TypeUnit::Vk(VK_RETURN.0));
                prev_cr = true;
                continue;
            }
            '\n' => {
                if !prev_cr {
                    out.push(TypeUnit::Vk(VK_RETURN.0));
                }
            }
            '\t' => out.push(TypeUnit::Vk(VK_TAB.0)),
            c => {
                let mut buf = [0u16; 2];
                out.extend(c.encode_utf16(&mut buf).iter().map(|&u| TypeUnit::Unit(u)));
            }
        }
        prev_cr = false;
    }
    out
}

/// Type `text` as Unicode keystrokes (fallback when the clipboard path is unsuitable).
/// Sent in modest batches so the target's input queue is not flooded.
pub fn type_unicode(text: &str) -> bool {
    let mut ok = true;
    let plan = typing_plan(text);
    for batch in plan.chunks(64) {
        let mut inputs = Vec::with_capacity(batch.len() * 2);
        for u in batch {
            match *u {
                TypeUnit::Unit(w) => {
                    inputs.push(key_input(0, w, KEYEVENTF_UNICODE));
                    inputs.push(key_input(0, w, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
                }
                TypeUnit::Vk(vk) => {
                    inputs.push(key_input(vk, 0, KEYBD_EVENT_FLAGS(0)));
                    inputs.push(key_input(vk, 0, KEYEVENTF_KEYUP));
                }
            }
        }
        ok &= send(&inputs);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    ok
}

#[cfg(test)]
mod tests {
    #[test]
    fn undo_is_ctrl_z_balanced() {
        let seq = undo_sequence();
        assert_eq!(
            seq.first(),
            Some(&KeyStep {
                vk: VK_CONTROL.0,
                up: false
            })
        );
        assert_eq!(
            seq.last(),
            Some(&KeyStep {
                vk: VK_CONTROL.0,
                up: true
            })
        );
        assert!(seq.contains(&KeyStep {
            vk: VK_Z,
            up: false
        }));
    }

    #[test]
    fn backspaces_are_press_release_pairs() {
        let seq = backspace_sequence(3);
        assert_eq!(seq.len(), 6);
        assert!(seq
            .chunks(2)
            .all(|p| !p[0].up && p[1].up && p[0].vk == VK_BACK));
        assert!(backspace_sequence(0).is_empty());
    }

    use super::*;

    fn s(vk: u16, up: bool) -> KeyStep {
        KeyStep { vk, up }
    }

    #[test]
    fn ctrl_v_sequence() {
        assert_eq!(
            chord_sequence(PasteMethod::CtrlV).unwrap(),
            vec![s(0x11, false), s(0x56, false), s(0x56, true), s(0x11, true)]
        );
    }

    #[test]
    fn ctrl_shift_v_releases_in_reverse() {
        assert_eq!(
            chord_sequence(PasteMethod::CtrlShiftV).unwrap(),
            vec![
                s(0x11, false),
                s(0x10, false),
                s(0x56, false),
                s(0x56, true),
                s(0x10, true),
                s(0x11, true)
            ]
        );
    }

    #[test]
    fn shift_insert_sequence() {
        assert_eq!(
            chord_sequence(PasteMethod::ShiftInsert).unwrap(),
            vec![s(0x10, false), s(0x2D, false), s(0x2D, true), s(0x10, true)]
        );
    }

    #[test]
    fn non_chord_methods() {
        assert!(chord_sequence(PasteMethod::UiaValue).is_none());
        assert!(chord_sequence(PasteMethod::UnicodeTyping).is_none());
        assert!(!send_paste_chord(PasteMethod::UiaValue));
    }

    #[test]
    fn typing_plan_basic_and_surrogates() {
        assert_eq!(
            typing_plan("a\r\nb\tc"),
            vec![
                TypeUnit::Unit(b'a' as u16),
                TypeUnit::Vk(0x0D),
                TypeUnit::Unit(b'b' as u16),
                TypeUnit::Vk(0x09),
                TypeUnit::Unit(b'c' as u16)
            ]
        );
        // U+1F600 is a surrogate pair.
        assert_eq!(
            typing_plan("\u{1F600}"),
            vec![TypeUnit::Unit(0xD83D), TypeUnit::Unit(0xDE00)]
        );
        assert_eq!(typing_plan("a\nb").len(), 3);
    }

    #[test]
    fn events_are_tagged() {
        let i = key_input(0x56, 0, KEYBD_EVENT_FLAGS(0));
        // SAFETY: we just built the keyboard variant of the union.
        assert_eq!(unsafe { i.Anonymous.ki }.dwExtraInfo, SLOPFLOW_INJECTED_TAG);
    }

    /// Sends Ctrl+V to whatever window is focused. Run manually only.
    #[test]
    #[ignore = "injects real keystrokes into the focused window"]
    fn manual_send_ctrl_v() {
        assert!(send_paste_chord(PasteMethod::CtrlV));
    }

    /// Types text into the focused window. Run manually only.
    #[test]
    #[ignore = "injects real keystrokes into the focused window"]
    fn manual_type_unicode() {
        assert!(type_unicode("SlopFlow \u{00e9}\u{1F600}\n"));
    }
}
