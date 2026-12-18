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
use crate::settings::{get_settings, write_settings, AppSettings, PasteMethod as HandyPasteMethod};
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
///
/// Never leaves the user without their text: whenever the paste is withheld (except for a
/// password field) or fails, the transcript is put on the clipboard so Ctrl+V works.
pub fn paste(text: String, app: AppHandle) -> Result<PasteOutcome, String> {
    #[cfg(windows)]
    if let Some(reason) = withhold_reason(&app, &text) {
        if reason == WithholdReason::PasswordField {
            log::warn!("SlopFlow: paste withheld (password field); transcript kept in History");
        } else {
            log::warn!("SlopFlow: paste withheld ({reason:?}); transcript copied to the clipboard");
            copy_fallback(&app, &text);
        }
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
    match &result {
        Ok(PasteOutcome::Pasted) => on_pasted(&app, &text),
        Ok(_) => copy_fallback(&app, &text),
        Err(e) => {
            log::warn!("SlopFlow: paste failed ({e}); transcript copied to the clipboard");
            copy_fallback(&app, &text);
        }
    }
    result
}

/// Put the transcript on the clipboard after a paste that did not happen.
fn copy_fallback(app: &AppHandle, text: &str) {
    if text.trim().is_empty() {
        return;
    }
    if let Err(e) = crate::clipboard::write_text_to_clipboard(app, text) {
        log::warn!("SlopFlow: could not copy the transcript to the clipboard either: {e}");
    }
}

/// SlopFlow's `paste.restore_clipboard = false` leaves every transcript on the clipboard
/// (Handy's `CopyToClipboard`), so a paste that went nowhere is one Ctrl+V away.
fn with_clipboard_policy(app: &AppHandle, mut settings: AppSettings) -> AppSettings {
    use tauri::Manager as _;
    let keep = app
        .try_state::<super::SlopFlowState>()
        .is_some_and(|s| !s.settings().paste.restore_clipboard);
    if keep {
        settings.clipboard_handling = crate::settings::ClipboardHandling::CopyToClipboard;
    }
    settings
}

/// Most a paste waits for the UIA password-field query. It normally answers in a few ms; a
/// hung target app would otherwise stall the paste thread.
#[cfg(windows)]
const PASSWORD_CHECK_BUDGET_MS: u32 = 200;

/// The foreground window now, with its password-field flag from a budgeted UIA query. When
/// the query cannot answer in time, the press-time snapshot's flag stands in: the focus
/// comparison in `decide_with` has already established it is the same target.
#[cfg(windows)]
fn foreground_now(press: &DictationContext) -> Option<slopflow_core::contracts::ForegroundInfo> {
    let mut now = slopflow_win::focus::foreground_window_info()?;
    now.is_password_focus = slopflow_win::uia::focused_is_password_within(PASSWORD_CHECK_BUDGET_MS)
        .unwrap_or(press.is_password);
    Some(now)
}

/// Handy's paste settings with the press target's app-profile overrides (one-line hook in
/// `clipboard::paste`). A profile's paste method replaces a clipboard-chord method, which is
/// what terminals need (Ctrl+Shift+V, Shift+Insert); a deliberate global choice of Direct,
/// None or an external script is left alone. A profile can add a trailing space, never
/// remove the user's own.
pub fn with_profile_overrides(app: &AppHandle, settings: AppSettings) -> AppSettings {
    let mut settings = with_clipboard_policy(app, settings);
    let Some(profile) = press_profile(app) else {
        return settings;
    };
    settings.append_trailing_space |= profile.trailing_space;
    let chord = matches!(
        settings.paste_method,
        HandyPasteMethod::CtrlV | HandyPasteMethod::CtrlShiftV | HandyPasteMethod::ShiftInsert
    );
    if let (true, Some(method)) = (chord, profile.paste_method.and_then(handy_method)) {
        if method != settings.paste_method {
            log::debug!(
                "SlopFlow: profile {} pastes with {method:?} instead of {:?}",
                profile.id,
                settings.paste_method
            );
            settings.paste_method = method;
        }
    }
    settings
}

/// Handy's paste method for a profile's. `UiaValue` has none: `SetValue` would replace the
/// whole field, so the global method stays.
fn handy_method(m: slopflow_core::contracts::PasteMethod) -> Option<HandyPasteMethod> {
    use slopflow_core::contracts::PasteMethod as M;
    Some(match m {
        M::CtrlV => HandyPasteMethod::CtrlV,
        M::CtrlShiftV => HandyPasteMethod::CtrlShiftV,
        M::ShiftInsert => HandyPasteMethod::ShiftInsert,
        M::UnicodeTyping => HandyPasteMethod::Direct,
        M::UiaValue => return None,
    })
}

/// The app profile of the current dictation's press target.
fn press_profile(app: &AppHandle) -> Option<slopflow_core::contracts::AppProfile> {
    use tauri::Manager as _;
    let ctx = super::pipeline::press_context()?;
    let settings = app.try_state::<super::SlopFlowState>()?.settings();
    super::pipeline::profile_for(&settings, &ctx)
}

/// The target and length of the last successful paste.
#[cfg(windows)]
static LAST_PASTE: std::sync::Mutex<Option<(u64, usize)>> = std::sync::Mutex::new(None);

fn on_pasted(app: &AppHandle, text: &str) {
    #[cfg(windows)]
    {
        let trailing =
            usize::from(with_profile_overrides(app, get_settings(app)).append_trailing_space);
        let chars = text.chars().filter(|&c| c != '\r').count() + trailing;
        let hwnd = super::pipeline::press_context()
            .map(|c| c.hwnd)
            .filter(|&h| h != 0)
            .or_else(|| slopflow_win::focus::foreground_window_info().map(|f| f.hwnd));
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
    let press = super::pipeline::press_context().unwrap_or_default();
    let now = foreground_now(&press)?;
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
    // Focus moving during a dictation (e.g. the user clicked into the field they meant)
    // pastes where focus is now, unless the user asked to verify it. The password and
    // elevation checks below still apply to the new target.
    let verify_focus = app
        .try_state::<super::SlopFlowState>()
        .map(|s| {
            let p = &s.settings().paste;
            p.verify_focus && !p.paste_into_new_focus
        })
        .unwrap_or(true);
    let mut press: DictationContext = super::pipeline::press_context().unwrap_or_default();
    let now = foreground_now(&press)?;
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
