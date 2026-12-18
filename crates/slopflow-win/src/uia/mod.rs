//! UI Automation helpers (work package P1-D). Context capture is P2-A.
//!
//! COM threading: each calling thread is initialised lazily as an STA via a thread-local
//! guard (`RPC_E_CHANGED_MODE` — thread already initialised as MTA by someone else — is
//! accepted; UIA works from either apartment). Calls can block on a hung target app, so keep
//! them off the UI/hook thread.

use slopflow_core::contracts::DictationContext;
use std::cell::Cell;
use windows::core::{Interface, BSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationValuePattern,
    UIA_ValuePatternId,
};

#[derive(Debug, thiserror::Error)]
pub enum UiaError {
    #[error("UI Automation unavailable: {0}")]
    Unavailable(String),
    #[error("no focused element")]
    NoFocus,
    #[error("focused element has no writable value pattern")]
    NoValuePattern,
    #[error("windows error: {0}")]
    Windows(String),
}

impl From<windows::core::Error> for UiaError {
    fn from(e: windows::core::Error) -> Self {
        UiaError::Windows(e.to_string())
    }
}

thread_local! {
    static COM_READY: Cell<bool> = const { Cell::new(false) };
}

fn ensure_com() {
    COM_READY.with(|r| {
        if !r.get() {
            // SAFETY: plain COM initialisation for the current thread. Success, S_FALSE and
            // RPC_E_CHANGED_MODE all leave COM usable; we never CoUninitialize (thread-lifetime).
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            r.set(true);
        }
    });
}

fn automation() -> Result<IUIAutomation, UiaError> {
    ensure_com();
    // SAFETY: standard COM activation of the UIA client object.
    unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| UiaError::Unavailable(e.to_string()))
}

fn focused_element() -> Result<IUIAutomationElement, UiaError> {
    let uia = automation()?;
    // SAFETY: COM call on a live interface pointer.
    unsafe { uia.GetFocusedElement() }.map_err(|_| UiaError::NoFocus)
}

/// Does the focused element have `IsPassword` set? `None` if UIA/focus is unavailable
/// (callers should then rely on the other withhold rules).
pub fn focused_is_password() -> Option<bool> {
    let el = focused_element().ok()?;
    // SAFETY: COM call on a live interface pointer.
    unsafe { el.CurrentIsPassword() }.ok().map(|b| b.as_bool())
}

fn value_pattern(el: &IUIAutomationElement) -> Result<IUIAutomationValuePattern, UiaError> {
    // SAFETY: COM calls on live interface pointers.
    let unk = unsafe { el.GetCurrentPattern(UIA_ValuePatternId) }
        .map_err(|_| UiaError::NoValuePattern)?;
    unk.cast::<IUIAutomationValuePattern>()
        .map_err(|_| UiaError::NoValuePattern)
}

/// ValuePattern fallback: replace the focused element's whole value with `text`.
/// Refuses read-only elements and password fields.
pub fn set_focused_value(text: &str) -> Result<(), UiaError> {
    let el = focused_element()?;
    // SAFETY: COM call on a live interface pointer.
    if unsafe { el.CurrentIsPassword() }
        .map(|b| b.as_bool())
        .unwrap_or(false)
    {
        return Err(UiaError::NoValuePattern);
    }
    let pat = value_pattern(&el)?;
    // SAFETY: COM calls on live interface pointers.
    unsafe {
        if pat.CurrentIsReadOnly().map(|b| b.as_bool()).unwrap_or(true) {
            return Err(UiaError::NoValuePattern);
        }
        pat.SetValue(&BSTR::from(text))?;
    }
    Ok(())
}

/// Truncate to at most `max` chars, keeping the END (text nearest the caret matters most).
pub fn tail_chars(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        s.to_string()
    } else {
        s.chars().skip(n - max).collect()
    }
}

/// Minimal read of the focused element's value (ValuePattern), last `max` chars.
/// Never returns password content.
pub fn read_focused_text(max: usize) -> Option<String> {
    let el = focused_element().ok()?;
    // SAFETY: COM calls on live interface pointers.
    unsafe {
        if el.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(false) {
            return None;
        }
        let pat = value_pattern(&el).ok()?;
        let v = pat.CurrentValue().ok()?;
        Some(tail_chars(&v.to_string(), max))
    }
}

/// STUB for P2-A: full context capture (control type, selected text, text around the caret)
/// within `budget_ms`. Always returns `None` until P2-A implements it.
pub fn capture_context(_budget_ms: u32) -> Option<DictationContext> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_chars_keeps_end() {
        assert_eq!(tail_chars("hello world", 5), "world");
        assert_eq!(tail_chars("hi", 5), "hi");
        assert_eq!(tail_chars("a\u{1F600}bc", 3), "\u{1F600}bc");
        assert_eq!(tail_chars("abc", 0), "");
    }

    #[test]
    fn capture_context_is_a_stub() {
        assert!(capture_context(150).is_none());
    }

    /// Read-only, but depends on the live desktop focus; run manually.
    #[test]
    #[ignore = "queries the live focused element"]
    fn manual_focused_queries() {
        let _ = focused_is_password();
        let _ = read_focused_text(200);
    }

    /// WRITES into the focused control. Run manually only.
    #[test]
    #[ignore = "writes into the focused control"]
    fn manual_set_value() {
        let _ = set_focused_value("slopflow test");
    }
}
