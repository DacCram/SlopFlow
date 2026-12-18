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
    crate::clipboard::paste(text, app)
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
