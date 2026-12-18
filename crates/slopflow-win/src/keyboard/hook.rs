//! Optional dedicated `WH_KEYBOARD_LL` hook for the PTT key. Prefer driving `PttMachine` from
//! handy-keys; use this only if hardware testing shows a gap (see docs/DECISIONS.md D-08).
//!
//! The callback runs on the hook thread inside the OS hook timeout: keep it fast (feed the
//! machine, push actions to a channel, return the verdict). Only one hook may be installed
//! per process.

use super::monotonic_ms;
use slopflow_core::contracts::{
    HookVerdict, Modifiers, PttConfig, PttInput, SLOPFLOW_INJECTED_TAG,
};
use std::sync::mpsc;
use std::sync::{Arc, RwLock};
use std::thread::JoinHandle;
use windows::Win32::Foundation::{HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK,
    KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_QUIT,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

pub type PttCallback = Box<dyn Fn(PttInput) -> HookVerdict + Send + Sync>;

struct Ctx {
    vk: u32,
    cb: PttCallback,
}

static CTX: RwLock<Option<Arc<Ctx>>> = RwLock::new(None);

pub struct KeyboardHook {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

fn is_modifier_vk(vk: u32) -> bool {
    // Generic and left/right-specific shift/ctrl/alt/win.
    matches!(vk, 0x10 | 0x11 | 0x12 | 0xA0..=0xA5 | 0x5B | 0x5C)
}

fn modifiers_now() -> Modifiers {
    let d = |vk: u16| {
        super::state_is_down(unsafe {
            // SAFETY: plain query call, no pointers.
            GetAsyncKeyState(i32::from(vk))
        })
    };
    Modifiers {
        shift: d(VK_SHIFT.0),
        ctrl: d(VK_CONTROL.0),
        alt: d(VK_MENU.0),
        win: d(VK_LWIN.0) || d(VK_RWIN.0),
    }
}

/// Translate a raw LL event into a `PttInput` (pure; unit-tested).
fn classify(
    vk: u32,
    ptt_vk: u32,
    down: bool,
    flags: u32,
    extra: usize,
    mods: Modifiers,
) -> Option<PttInput> {
    let t = monotonic_ms();
    let injected = flags & LLKHF_INJECTED.0 != 0 || extra == SLOPFLOW_INJECTED_TAG;
    if vk == ptt_vk {
        return Some(if down {
            PttInput::KeyDown { t, mods, injected }
        } else {
            PttInput::KeyUp { t, mods, injected }
        });
    }
    if down && !injected && !is_modifier_vk(vk) {
        return Some(PttInput::OtherKeyDown { t, vk });
    }
    None
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // Clone the Arc out so the lock is not held while the callback runs.
        let ctx = CTX.read().ok().and_then(|g| g.clone());
        if let Some(ctx) = ctx {
            // SAFETY: for code >= 0 and WH_KEYBOARD_LL, lparam points to a KBDLLHOOKSTRUCT
            // valid for the duration of this call.
            let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
            let msg = wparam.0 as u32;
            let down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
            let up = matches!(msg, WM_KEYUP | WM_SYSKEYUP);
            if down || up {
                let mods = if kb.vkCode == ctx.vk {
                    modifiers_now()
                } else {
                    Modifiers::default()
                };
                if let Some(input) =
                    classify(kb.vkCode, ctx.vk, down, kb.flags.0, kb.dwExtraInfo, mods)
                {
                    let is_ptt_key = kb.vkCode == ctx.vk;
                    let verdict = (ctx.cb)(input);
                    if is_ptt_key && verdict == HookVerdict::Swallow {
                        return LRESULT(1);
                    }
                }
            }
        }
    }
    // SAFETY: forwarding the unmodified hook arguments.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

impl KeyboardHook {
    /// Install the hook on a dedicated thread with its own message loop.
    pub fn install(cfg: PttConfig, callback: PttCallback) -> Result<Self, String> {
        {
            let mut g = CTX
                .write()
                .map_err(|_| "hook context poisoned".to_string())?;
            if g.is_some() {
                return Err("a KeyboardHook is already installed".into());
            }
            *g = Some(Arc::new(Ctx {
                vk: cfg.vk,
                cb: callback,
            }));
        }
        let (tx, rx) = mpsc::channel::<Result<u32, String>>();
        let thread = std::thread::Builder::new()
            .name("slopflow-keyboard-hook".into())
            .spawn(move || {
                // SAFETY: standard LL hook setup; module handle is that of this process.
                let hook: HHOOK = unsafe {
                    let hmod = GetModuleHandleW(None).map(|h| HINSTANCE(h.0)).ok();
                    match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hmod, 0) {
                        Ok(h) => h,
                        Err(e) => {
                            let _ = tx.send(Err(format!("SetWindowsHookExW failed: {e}")));
                            return;
                        }
                    }
                };
                let _ = tx.send(Ok(unsafe { GetCurrentThreadId() }));
                let mut msg = MSG::default();
                // SAFETY: message loop on the thread that owns the hook; ends on WM_QUIT.
                unsafe {
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
                    let _ = UnhookWindowsHookEx(hook);
                }
            })
            .map_err(|e| e.to_string())?;
        match rx.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Self::clear_ctx();
                Err(e)
            }
            Err(_) => {
                Self::clear_ctx();
                Err("hook thread exited unexpectedly".into())
            }
        }
    }

    fn clear_ctx() {
        if let Ok(mut g) = CTX.write() {
            *g = None;
        }
    }
}

impl Drop for KeyboardHook {
    fn drop(&mut self) {
        // SAFETY: posting WM_QUIT to our own hook thread's queue.
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        Self::clear_ctx();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO: Modifiers = Modifiers {
        shift: false,
        ctrl: false,
        alt: false,
        win: false,
    };

    #[test]
    fn classify_ptt_key_edges() {
        assert!(matches!(
            classify(0x14, 0x14, true, 0, 0, NO),
            Some(PttInput::KeyDown {
                injected: false,
                ..
            })
        ));
        assert!(matches!(
            classify(0x14, 0x14, false, 0, 0, NO),
            Some(PttInput::KeyUp {
                injected: false,
                ..
            })
        ));
    }

    #[test]
    fn classify_marks_injected_by_flag_and_tag() {
        assert!(matches!(
            classify(0x14, 0x14, true, LLKHF_INJECTED.0, 0, NO),
            Some(PttInput::KeyDown { injected: true, .. })
        ));
        assert!(matches!(
            classify(0x14, 0x14, true, 0, SLOPFLOW_INJECTED_TAG, NO),
            Some(PttInput::KeyDown { injected: true, .. })
        ));
    }

    #[test]
    fn classify_other_keys() {
        assert!(matches!(
            classify(0x41, 0x14, true, 0, 0, NO),
            Some(PttInput::OtherKeyDown { vk: 0x41, .. })
        ));
        assert!(classify(0x41, 0x14, false, 0, 0, NO).is_none()); // key-up of other key
        assert!(classify(0xA0, 0x14, true, 0, 0, NO).is_none()); // Shift
        assert!(classify(0x41, 0x14, true, LLKHF_INJECTED.0, 0, NO).is_none());
    }

    /// Installs a real global hook (does not swallow anything with a pass-through callback,
    /// but still touches the live keyboard pipeline). Run manually only.
    #[test]
    #[ignore = "installs a global low-level keyboard hook"]
    fn install_and_drop() {
        let h = KeyboardHook::install(PttConfig::default(), Box::new(|_| HookVerdict::PassThrough))
            .expect("install");
        drop(h);
    }
}
