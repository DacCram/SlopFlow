//! Per-dictation pipeline hooks (P1-B/C/D, P2-A/B), each called from a single line in
//! `actions.rs`:
//! * [`begin_session`] — top of `TranscribeAction::start`: snapshot the target window at key
//!   press (off the coordinator thread; UIA can block on a hung app).
//! * `condition_audio`, `cleanup`, `learn` — added as their packages land.
//!
//! The press snapshot is what `paste_guard` compares against at paste time.

use slopflow_core::contracts::DictationContext;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::AppHandle;

/// Bumped on every key press; a snapshot is only trusted if it belongs to the latest press.
static SESSION: AtomicU64 = AtomicU64::new(0);
static PRESS: Mutex<Option<(u64, DictationContext)>> = Mutex::new(None);

/// Record the foreground target at key press. Returns immediately; the snapshot is taken on
/// a short-lived thread and is simply absent if it has not finished by paste time.
pub fn begin_session(_app: &AppHandle) {
    let session = SESSION.fetch_add(1, Ordering::AcqRel) + 1;
    if let Ok(mut guard) = PRESS.lock() {
        *guard = None;
    }
    #[cfg(windows)]
    {
        let spawned = std::thread::Builder::new()
            .name("slopflow-press-context".into())
            .spawn(move || {
                let Some(fg) = slopflow_win::focus::foreground_info() else {
                    return;
                };
                let ctx = DictationContext {
                    hwnd: fg.hwnd,
                    focus_hwnd: fg.focus_hwnd,
                    process_name: fg.process_name,
                    process_id: fg.process_id,
                    window_title: fg.window_title,
                    is_password: fg.is_password_focus,
                    is_elevated: fg.is_elevated,
                    ..Default::default()
                };
                if SESSION.load(Ordering::Acquire) == session {
                    if let Ok(mut guard) = PRESS.lock() {
                        *guard = Some((session, ctx));
                    }
                }
            });
        if let Err(e) = spawned {
            log::warn!("SlopFlow: press-context thread failed to start: {e}");
        }
    }
}

/// The press-time context of the current dictation, if it was captured.
pub fn press_context() -> Option<DictationContext> {
    let current = SESSION.load(Ordering::Acquire);
    PRESS.lock().ok().and_then(|g| {
        g.as_ref()
            .filter(|(s, _)| *s == current)
            .map(|(_, c)| c.clone())
    })
}
