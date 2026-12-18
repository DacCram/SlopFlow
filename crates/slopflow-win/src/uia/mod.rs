//! UI Automation helpers (P1-D value pattern, P2-A press-time context capture).
//!
//! COM threading: each calling thread is initialised lazily as an STA via a thread-local
//! guard (`RPC_E_CHANGED_MODE` — thread already initialised as MTA by someone else — is
//! accepted; UIA works from either apartment). Calls can block on a hung target app, so keep
//! them off the UI/hook thread.

use slopflow_core::context::RawContext;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use windows::core::{Interface, BOOL, BSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationTextPattern2, IUIAutomationTextRange, IUIAutomationValuePattern,
    TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start, TextUnit_Character,
    UIA_TextPattern2Id, UIA_TextPatternId, UIA_ValuePatternId,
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

/// Maximum characters read for a selection (a bit above the core's cap so it can clip).
const SELECTION_READ_CHARS: i32 = 1200;
/// Extra characters requested around the caret (core clips to 400/200 afterwards).
const BEFORE_READ_CHARS: i32 = 400;
const AFTER_READ_CHARS: i32 = 200;

/// Name of a UIA ControlType id (`UIA_*ControlTypeId`), for the few types that matter.
pub fn control_type_name(id: i32) -> String {
    match id {
        50000 => "Button",
        50002 => "CheckBox",
        50003 => "ComboBox",
        50004 => "Edit",
        50005 => "Hyperlink",
        50007 => "ListItem",
        50008 => "List",
        50011 => "MenuItem",
        50020 => "Text",
        50025 => "Custom",
        50026 => "Group",
        50030 => "Document",
        50032 => "Window",
        50033 => "Pane",
        other => return format!("ControlType{other}"),
    }
    .to_string()
}

/// Shared, progressively filled result of a worker thread plus a "finished" flag.
struct Progress<T> {
    inner: Arc<(Mutex<(T, bool)>, Condvar)>,
}

impl<T> Clone for Progress<T> {
    fn clone(&self) -> Self {
        Progress {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T> Progress<T> {
    fn update(&self, f: impl FnOnce(&mut T)) {
        if let Ok(mut g) = self.inner.0.lock() {
            f(&mut g.0);
        }
    }

    fn finish(&self) {
        if let Ok(mut g) = self.inner.0.lock() {
            g.1 = true;
        }
        self.inner.1.notify_all();
    }
}

/// Run `work` on a fresh thread and wait at most `budget_ms` for it. Returns whatever the
/// worker had published by then and whether it finished. A hung worker is detached (it cannot
/// be killed; it ends when the target app answers or the process exits).
#[allow(clippy::let_and_return)] // the binding ends the guard borrow before `progress` drops
fn run_with_budget<T: Default + Clone + Send + 'static>(
    budget_ms: u32,
    work: impl FnOnce(Progress<T>) + Send + 'static,
) -> (T, bool) {
    let progress = Progress {
        inner: Arc::new((Mutex::new((T::default(), false)), Condvar::new())),
    };
    let worker = progress.clone();
    let spawned = std::thread::Builder::new()
        .name("slopflow-uia-capture".into())
        .spawn(move || {
            work(worker.clone());
            worker.finish();
        });
    if spawned.is_err() {
        return (T::default(), false);
    }
    let (lock, cv) = &*progress.inner;
    let Ok(guard) = lock.lock() else {
        return (T::default(), false);
    };
    let waited = cv.wait_timeout_while(guard, Duration::from_millis(budget_ms as u64), |g| !g.1);
    let out = match waited {
        Ok((g, _)) => (g.0.clone(), g.1),
        Err(_) => (T::default(), false),
    };
    out
}

/// True while a password-focus worker is still running (possibly hung on an unresponsive app).
static PASSWORD_BUSY: AtomicBool = AtomicBool::new(false);

/// Clears [`PASSWORD_BUSY`] when dropped.
struct PasswordBusyGuard;

impl Drop for PasswordBusyGuard {
    fn drop(&mut self) {
        PASSWORD_BUSY.store(false, Ordering::Release);
    }
}

/// [`focused_is_password`] with a time budget: UIA blocks while the focused app is hung, and
/// callers on the paste path must not. `None` when UIA is unavailable, the budget ran out, or
/// an earlier query is still stuck (at most one worker thread at a time).
pub fn focused_is_password_within(budget_ms: u32) -> Option<bool> {
    if PASSWORD_BUSY.swap(true, Ordering::AcqRel) {
        log::debug!("uia password check skipped: previous worker still running");
        return None;
    }
    let guard = PasswordBusyGuard;
    let (answer, finished) = run_with_budget::<Option<bool>>(budget_ms, move |p| {
        let _guard = guard;
        let v = focused_is_password();
        p.update(|r| *r = v);
    });
    if !finished {
        log::debug!("uia password check hit its {budget_ms} ms budget");
    }
    answer
}

/// True while a capture worker is still running (possibly hung on an unresponsive app).
static CAPTURE_BUSY: AtomicBool = AtomicBool::new(false);

/// Clears [`CAPTURE_BUSY`] when dropped: when the worker ends, or when it never started.
struct BusyGuard;

impl Drop for BusyGuard {
    fn drop(&mut self) {
        CAPTURE_BUSY.store(false, Ordering::Release);
    }
}

/// Press-time context capture within `budget_ms`.
///
/// Everything runs on a dedicated short-lived STA worker thread because UIA calls block on
/// hung target apps. Order of work: foreground window + process ([`crate::focus`]), focused
/// element, `IsPassword`, and only if that is false the selection and the text around the
/// caret. On timeout the fields gathered so far are returned (text fields stay `None`).
/// Returns `None` if no foreground window was identified in time, or if a previous capture is
/// still stuck (a hung worker is never stacked on).
///
/// Text sources, best first: TextPattern2 caret range, TextPattern selection range, and for
/// plain edits ValuePattern (ASSUMES the caret is at the end of the value, so only
/// `text_before_caret` is filled). Nothing is read from password fields.
pub fn capture_context(budget_ms: u32) -> Option<RawContext> {
    if CAPTURE_BUSY.swap(true, Ordering::AcqRel) {
        log::debug!("uia capture skipped: previous worker still running");
        return None;
    }
    let guard = BusyGuard;
    let (raw, finished) = run_with_budget::<RawContext>(budget_ms, move |p| {
        let _guard = guard;
        capture_worker(&p);
    });
    if !finished {
        log::debug!("uia capture hit its {budget_ms} ms budget; returning partial context");
    }
    (raw.hwnd != 0).then_some(raw)
}

fn capture_worker(p: &Progress<RawContext>) {
    let Some(fg) = crate::focus::foreground_info() else {
        return;
    };
    let password_hint = fg.is_password_focus;
    p.update(|r| {
        r.hwnd = fg.hwnd;
        r.focus_hwnd = fg.focus_hwnd;
        r.process_name = fg.process_name.clone();
        r.process_id = fg.process_id;
        r.window_title = fg.window_title.clone();
        r.is_elevated = fg.is_elevated;
        r.is_password = password_hint;
    });
    if password_hint {
        return;
    }
    let Ok(el) = focused_element() else {
        return;
    };
    // SAFETY: COM calls on live interface pointers.
    unsafe {
        let is_password = el.CurrentIsPassword().map(|b| b.as_bool()).unwrap_or(false);
        let ctype = el.CurrentControlType().ok().map(|c| control_type_name(c.0));
        p.update(|r| {
            r.is_password = is_password;
            r.focused_control_type = ctype;
        });
        if is_password {
            return;
        }
    }
    let text = read_text_around_caret(&el);
    p.update(|r| {
        r.selected_text = text.selected;
        r.text_before_caret = text.before;
        r.text_after_caret = text.after;
    });
}

#[derive(Default)]
struct CaretText {
    selected: Option<String>,
    before: Option<String>,
    after: Option<String>,
}

fn range_text(range: &IUIAutomationTextRange, max: i32) -> Option<String> {
    // SAFETY: COM call on a live interface pointer; `max` bounds the returned length.
    let t = unsafe { range.GetText(max) }.ok()?.to_string();
    (!t.is_empty()).then_some(t)
}

fn read_text_around_caret(el: &IUIAutomationElement) -> CaretText {
    // SAFETY: COM calls on live interface pointers throughout.
    unsafe {
        if let Ok(unk) = el.GetCurrentPattern(UIA_TextPatternId) {
            if let Ok(tp) = unk.cast::<IUIAutomationTextPattern>() {
                let mut out = CaretText::default();
                // The selection range doubles as the caret when TextPattern2 is missing.
                let sel = tp.GetSelection().ok().and_then(|arr| {
                    (arr.Length().unwrap_or(0) > 0)
                        .then(|| arr.GetElement(0).ok())
                        .flatten()
                });
                if let Some(s) = &sel {
                    out.selected = range_text(s, SELECTION_READ_CHARS);
                }
                let mut caret = None;
                if let Ok(unk2) = el.GetCurrentPattern(UIA_TextPattern2Id) {
                    if let Ok(tp2) = unk2.cast::<IUIAutomationTextPattern2>() {
                        let mut active = BOOL(0);
                        if let Ok(r) = tp2.GetCaretRange(&mut active) {
                            caret = Some(r);
                        }
                    }
                }
                let caret = caret.or(sel);
                if let Some(c) = caret {
                    out.before = text_before(&c);
                    out.after = text_after(&c);
                    return out;
                }
                if out.selected.is_some() {
                    return out;
                }
            }
        }
        // ValuePattern fallback: caret position unknown, assume end of value.
        if let Ok(pat) = value_pattern(el) {
            if let Ok(v) = pat.CurrentValue() {
                let v = v.to_string();
                if !v.is_empty() {
                    return CaretText {
                        selected: None,
                        before: Some(tail_chars(&v, BEFORE_READ_CHARS as usize)),
                        after: None,
                    };
                }
            }
        }
    }
    CaretText::default()
}

unsafe fn text_before(caret: &IUIAutomationTextRange) -> Option<String> {
    let r = caret.Clone().ok()?;
    r.MoveEndpointByRange(
        TextPatternRangeEndpoint_End,
        caret,
        TextPatternRangeEndpoint_Start,
    )
    .ok()?;
    r.MoveEndpointByUnit(
        TextPatternRangeEndpoint_Start,
        TextUnit_Character,
        -BEFORE_READ_CHARS,
    )
    .ok()?;
    range_text(&r, BEFORE_READ_CHARS)
}

unsafe fn text_after(caret: &IUIAutomationTextRange) -> Option<String> {
    let r = caret.Clone().ok()?;
    r.MoveEndpointByRange(
        TextPatternRangeEndpoint_Start,
        caret,
        TextPatternRangeEndpoint_End,
    )
    .ok()?;
    r.MoveEndpointByUnit(
        TextPatternRangeEndpoint_End,
        TextUnit_Character,
        AFTER_READ_CHARS,
    )
    .ok()?;
    range_text(&r, AFTER_READ_CHARS)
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
    fn control_type_names() {
        assert_eq!(control_type_name(50004), "Edit");
        assert_eq!(control_type_name(50030), "Document");
        assert_eq!(control_type_name(1), "ControlType1");
    }

    #[test]
    fn budget_returns_partial_result_from_a_hung_worker() {
        let t0 = std::time::Instant::now();
        let (v, done) = run_with_budget::<Vec<u32>>(60, |p| {
            p.update(|v| v.push(1));
            std::thread::sleep(Duration::from_millis(1500));
            p.update(|v| v.push(2));
        });
        assert!(!done);
        assert_eq!(v, vec![1]);
        assert!(t0.elapsed() < Duration::from_millis(1000));
    }

    #[test]
    fn budget_returns_early_when_worker_finishes() {
        let t0 = std::time::Instant::now();
        let (v, done) = run_with_budget::<u32>(2000, |p| p.update(|v| *v = 7));
        assert!(done);
        assert_eq!(v, 7);
        assert!(t0.elapsed() < Duration::from_millis(1000));
    }

    /// Reads the live desktop focus; run manually.
    #[test]
    fn password_check_never_runs_two_workers() {
        // Simulate a worker still stuck on a hung app: the next query returns at once.
        PASSWORD_BUSY.store(true, Ordering::Release);
        let t = std::time::Instant::now();
        assert_eq!(focused_is_password_within(5_000), None);
        assert!(t.elapsed() < Duration::from_millis(500));
        drop(PasswordBusyGuard);
        assert!(!PASSWORD_BUSY.load(Ordering::Acquire));
    }

    #[test]
    #[ignore = "queries the live focused element"]
    fn manual_capture_context() {
        let _ = capture_context(150);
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
