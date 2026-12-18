//! Hardened paste (P1-D, docs/DECISIONS.md D-13): wraps `clipboard::paste`.
//!
//! Before handing the text to Handy's paste path it re-checks the target against the
//! press-time snapshot (`pipeline::press_context`) with `slopflow_core::paste::decide_with`:
//! focus moved to another window/process, a password field, or an elevated target withholds
//! the paste. The transcript is never lost — Handy has already written it to History — and
//! the `slopflow://withheld` event carries it to the SlopFlow UI.
//!
//! Clipboard history exclusion comes from Handy's own `reliable_paste` transaction (it
//! publishes `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory=0`
//! and `CanUploadToCloudClipboard=0` and restores the user's clipboard on read receipts);
//! [`ensure_reliable_paste`] turns it on when SlopFlow's `exclude_from_clipboard_history`
//! setting asks for it.
//!
//! After a successful paste it remembers the target window and length (for the "scratch
//! that" spoken command) and hands the dictation to `learn` (history row + edit observer).

use crate::clipboard::PasteOutcome;
use crate::settings::{get_settings, write_settings, PasteMethod as HandyPasteMethod};
use tauri::AppHandle;

#[cfg(windows)]
use slopflow_core::contracts::{DictationContext, PasteDecision, WithholdReason};
#[cfg(windows)]
use tauri::{Emitter, Manager};

/// Payload of `slopflow://withheld`.
#[cfg(windows)]
#[derive(Clone, serde::Serialize)]
struct Withheld {
    text: String,
    reason: WithholdReason,
}

/// Drop-in replacement for `utils::paste` (same signature and outcomes).
pub fn paste(text: String, app: AppHandle) -> Result<PasteOutcome, String> {
    #[cfg(windows)]
    if let Some(reason) = withhold_reason(&app, &text) {
        log::warn!("SlopFlow: paste withheld ({reason:?}); transcript kept in History");
        let _ = app.emit(
            "slopflow://withheld",
            Withheld {
                text: text.clone(),
                reason,
            },
        );
        return match reason {
            WithholdReason::ElevatedTarget => Ok(PasteOutcome::Blocked),
            other => Err(format!("paste withheld by SlopFlow: {other:?}")),
        };
    }
    let result = crate::clipboard::paste(text.clone(), app.clone());
    if matches!(result, Ok(PasteOutcome::Pasted)) {
        on_pasted(&app, &text);
    }
    result
}

/// The target and length of the last successful paste.
#[cfg(windows)]
static LAST_PASTE: std::sync::Mutex<Option<(u64, usize)>> = std::sync::Mutex::new(None);

fn on_pasted(app: &AppHandle, text: &str) {
    #[cfg(windows)]
    {
        let trailing = usize::from(get_settings(app).append_trailing_space);
        let chars = text.chars().filter(|&c| c != '\r').count() + trailing;
        let hwnd = super::pipeline::press_context()
            .map(|c| c.hwnd)
            .filter(|&h| h != 0)
            .or_else(|| slopflow_win::focus::foreground_info().map(|f| f.hwnd));
        if let (Some(hwnd), Ok(mut last)) = (hwnd, LAST_PASTE.lock()) {
            *last = Some((hwnd, chars));
        }
    }
    super::learn::on_pasted(app, text);
}

/// Is the current foreground still the press target, and safe to send keys to?
#[cfg(windows)]
pub fn target_accepts_keys(app: &AppHandle) -> bool {
    withhold_reason(app, "x").is_none()
}

/// Length of the last paste, if the foreground is still the window it went into (and keys
/// may be sent there). Consumed: a second "scratch that" does nothing.
#[cfg(windows)]
pub fn last_paste_chars_in_target(app: &AppHandle) -> Option<usize> {
    const MAX_SCRATCH_CHARS: usize = 4000;
    let (hwnd, chars) = LAST_PASTE.lock().ok()?.take()?;
    let now = slopflow_win::focus::foreground_info()?;
    let ok = now.hwnd == hwnd && !now.is_password_focus && target_accepts_keys(app);
    (ok && chars <= MAX_SCRATCH_CHARS).then_some(chars)
}

#[cfg(windows)]
fn withhold_reason(app: &AppHandle, text: &str) -> Option<WithholdReason> {
    // Methods that only put text on the clipboard (or hand it to a script) never type into
    // the target, so there is nothing to guard.
    if matches!(
        get_settings(app).paste_method,
        HandyPasteMethod::None | HandyPasteMethod::ExternalScript
    ) {
        return None;
    }
    let verify_focus = app
        .try_state::<super::SlopFlowState>()
        .map(|s| s.settings().paste.verify_focus)
        .unwrap_or(true);
    let now = slopflow_win::focus::foreground_info()?;
    let mut press: DictationContext = super::pipeline::press_context().unwrap_or_default();
    if !verify_focus {
        // hwnd 0 = "unknown press target": decide() then skips the focus comparison.
        press.hwnd = 0;
    }
    let method = slopflow_core::paste::default_method(&now.process_name, Default::default());
    match slopflow_core::paste::decide_with(
        &press,
        &now,
        method,
        text,
        slopflow_win::focus::self_is_elevated(),
    ) {
        PasteDecision::Paste { .. } => None,
        // Handy already skips empty text and reports a missing target itself.
        PasteDecision::Withhold {
            reason: WithholdReason::EmptyText | WithholdReason::NoTarget,
        } => None,
        PasteDecision::Withhold { reason } => Some(reason),
    }
}

/// Turn on Handy's `reliable_paste` (history-excluded clipboard transaction) when SlopFlow's
/// `paste.exclude_from_clipboard_history` is set. Called once at startup.
pub fn ensure_reliable_paste(app: &AppHandle, exclude_from_history: bool) {
    if !cfg!(windows) || !exclude_from_history {
        return;
    }
    let mut settings = get_settings(app);
    if !settings.reliable_paste {
        settings.reliable_paste = true;
        write_settings(app, settings);
        log::info!("SlopFlow: enabled reliable_paste so dictations stay out of Win+V history");
    }
}
