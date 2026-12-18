//! Paste policy (work package P1-D): pure decisions only; execution is in `slopflow-win`.
//!
//! * [`decide`] — paste or withhold, given the context captured at key press and the
//!   foreground window right now.
//! * [`default_method`] — which chord/mechanism suits a target app.
//!
//! Frozen `WithholdReason` has no separate "private/excluded" variant, so sensitive contexts
//! (password, private, excluded process) map to `PasswordField`. A withheld text is never
//! lost: the caller keeps it for "paste last transcript".

use crate::contracts::{
    AppCategory, DictationContext, ForegroundInfo, PasteDecision, PasteMethod, WithholdReason,
};

/// Terminals that accept Ctrl+Shift+V (Ctrl+V is a literal ^V or is intercepted there).
const CTRL_SHIFT_V_TERMINALS: &[&str] = &[
    "windowsterminal.exe",
    "wt.exe",
    "mintty.exe",
    "alacritty.exe",
    "wezterm-gui.exe",
    "wezterm.exe",
    "kitty.exe",
    "tabby.exe",
    "hyper.exe",
    "terminus.exe",
    "putty.exe",
];

/// Legacy console hosts where Shift+Insert is the universally honoured paste.
const SHIFT_INSERT_TERMINALS: &[&str] = &[
    "conhost.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "openconsole.exe",
    "bash.exe",
    "wsl.exe",
    "wslhost.exe",
];

fn lower_exe(process_name: &str) -> String {
    // Accept either a bare exe name or a full path.
    let base = process_name.rsplit(['\\', '/']).next().unwrap_or("");
    base.trim().to_ascii_lowercase()
}

/// Is this process a known terminal emulator / console host?
pub fn is_terminal_process(process_name: &str) -> bool {
    let n = lower_exe(process_name);
    CTRL_SHIFT_V_TERMINALS.contains(&n.as_str()) || SHIFT_INSERT_TERMINALS.contains(&n.as_str())
}

/// Default paste mechanism for a target: terminals get a terminal chord, everything else
/// Ctrl+V. The process name wins over the category (a category alone is only a hint).
pub fn default_method(process_name: &str, category: AppCategory) -> PasteMethod {
    let n = lower_exe(process_name);
    if CTRL_SHIFT_V_TERMINALS.contains(&n.as_str()) {
        PasteMethod::CtrlShiftV
    } else if SHIFT_INSERT_TERMINALS.contains(&n.as_str()) {
        PasteMethod::ShiftInsert
    } else if category == AppCategory::Terminal {
        PasteMethod::CtrlShiftV
    } else {
        PasteMethod::CtrlV
    }
}

/// Decide assuming SlopFlow itself is NOT elevated (the normal case): an elevated target
/// then makes the paste be withheld, because UIPI silently drops `SendInput` into it.
pub fn decide(
    press_ctx: &DictationContext,
    now: &ForegroundInfo,
    method: PasteMethod,
    text: &str,
) -> PasteDecision {
    decide_with(press_ctx, now, method, text, false)
}

/// As [`decide`], with an explicit "are we elevated ourselves" flag. An elevated SlopFlow
/// can paste into elevated windows.
pub fn decide_with(
    press_ctx: &DictationContext,
    now: &ForegroundInfo,
    method: PasteMethod,
    text: &str,
    self_elevated: bool,
) -> PasteDecision {
    let withhold = |reason| PasteDecision::Withhold { reason };

    if text.trim().is_empty() {
        return withhold(WithholdReason::EmptyText);
    }
    if now.hwnd == 0 {
        return withhold(WithholdReason::NoTarget);
    }
    // Only a password field blocks the paste. Private windows and excluded apps still get
    // their text; `is_sensitive()` governs what is stored and learned, not what is pasted.
    if press_ctx.is_password || now.is_password_focus {
        return withhold(WithholdReason::PasswordField);
    }
    if focus_changed(press_ctx, now) {
        return withhold(WithholdReason::FocusChanged);
    }
    if (now.is_elevated || press_ctx.is_elevated) && !self_elevated {
        return withhold(WithholdReason::ElevatedTarget);
    }
    PasteDecision::Paste { method }
}

/// Did the foreground window/process change between key press and now? A press context with
/// no window (hwnd 0, e.g. capture failed) cannot be compared and is not treated as a change.
pub fn focus_changed(press_ctx: &DictationContext, now: &ForegroundInfo) -> bool {
    if press_ctx.hwnd == 0 {
        return false;
    }
    press_ctx.hwnd != now.hwnd
        || (press_ctx.process_id != 0
            && now.process_id != 0
            && press_ctx.process_id != now.process_id)
        || (!press_ctx.process_name.is_empty()
            && !now.process_name.is_empty()
            && !press_ctx
                .process_name
                .eq_ignore_ascii_case(&now.process_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> DictationContext {
        DictationContext {
            hwnd: 100,
            focus_hwnd: 101,
            process_name: "notepad.exe".into(),
            process_id: 42,
            window_title: "Untitled".into(),
            ..Default::default()
        }
    }

    fn fg() -> ForegroundInfo {
        ForegroundInfo {
            hwnd: 100,
            focus_hwnd: 101,
            process_name: "notepad.exe".into(),
            process_id: 42,
            window_title: "Untitled".into(),
            ..Default::default()
        }
    }

    fn reason(d: PasteDecision) -> WithholdReason {
        match d {
            PasteDecision::Withhold { reason } => reason,
            other => panic!("expected withhold, got {other:?}"),
        }
    }

    #[test]
    fn pastes_with_given_method() {
        assert_eq!(
            decide(&ctx(), &fg(), PasteMethod::CtrlV, "hello"),
            PasteDecision::Paste {
                method: PasteMethod::CtrlV
            }
        );
        assert_eq!(
            decide(&ctx(), &fg(), PasteMethod::UnicodeTyping, "hello"),
            PasteDecision::Paste {
                method: PasteMethod::UnicodeTyping
            }
        );
    }

    #[test]
    fn empty_and_whitespace_text() {
        for t in ["", "   ", "\n\t "] {
            assert_eq!(
                reason(decide(&ctx(), &fg(), PasteMethod::CtrlV, t)),
                WithholdReason::EmptyText
            );
        }
    }

    #[test]
    fn no_target_window() {
        let mut f = fg();
        f.hwnd = 0;
        assert_eq!(
            reason(decide(&ctx(), &f, PasteMethod::CtrlV, "x")),
            WithholdReason::NoTarget
        );
    }

    #[test]
    fn password_at_press() {
        let mut c = ctx();
        c.is_password = true;
        assert_eq!(
            reason(decide(&c, &fg(), PasteMethod::CtrlV, "x")),
            WithholdReason::PasswordField
        );
    }

    #[test]
    fn password_focus_now() {
        let mut f = fg();
        f.is_password_focus = true;
        assert_eq!(
            reason(decide(&ctx(), &f, PasteMethod::CtrlV, "x")),
            WithholdReason::PasswordField
        );
    }

    #[test]
    fn password_at_press_withholds() {
        let mut c = ctx();
        c.is_password = true;
        assert_eq!(
            reason(decide(&c, &fg(), PasteMethod::CtrlV, "x")),
            WithholdReason::PasswordField
        );
    }

    #[test]
    fn private_and_excluded_still_paste() {
        let mut c = ctx();
        c.is_private = true;
        assert!(matches!(
            decide(&c, &fg(), PasteMethod::CtrlV, "x"),
            PasteDecision::Paste { .. }
        ));
        let mut c = ctx();
        c.is_excluded = true;
        assert!(matches!(
            decide(&c, &fg(), PasteMethod::CtrlV, "x"),
            PasteDecision::Paste { .. }
        ));
    }

    #[test]
    fn different_window_withholds() {
        let mut f = fg();
        f.hwnd = 200;
        assert_eq!(
            reason(decide(&ctx(), &f, PasteMethod::CtrlV, "x")),
            WithholdReason::FocusChanged
        );
    }

    #[test]
    fn different_process_same_hwnd_withholds() {
        let mut f = fg();
        f.process_id = 43;
        assert_eq!(
            reason(decide(&ctx(), &f, PasteMethod::CtrlV, "x")),
            WithholdReason::FocusChanged
        );
        let mut f = fg();
        f.process_name = "Code.exe".into();
        assert_eq!(
            reason(decide(&ctx(), &f, PasteMethod::CtrlV, "x")),
            WithholdReason::FocusChanged
        );
    }

    #[test]
    fn process_name_compare_is_case_insensitive() {
        let mut f = fg();
        f.process_name = "NOTEPAD.EXE".into();
        assert!(matches!(
            decide(&ctx(), &f, PasteMethod::CtrlV, "x"),
            PasteDecision::Paste { .. }
        ));
    }

    #[test]
    fn same_window_different_control_is_not_a_change() {
        let mut f = fg();
        f.focus_hwnd = 999;
        assert!(matches!(
            decide(&ctx(), &f, PasteMethod::CtrlV, "x"),
            PasteDecision::Paste { .. }
        ));
    }

    #[test]
    fn missing_press_context_is_not_a_focus_change() {
        let c = DictationContext::default();
        assert!(matches!(
            decide(&c, &fg(), PasteMethod::CtrlV, "x"),
            PasteDecision::Paste { .. }
        ));
    }

    #[test]
    fn elevated_target_withheld_unless_self_elevated() {
        let mut f = fg();
        f.is_elevated = true;
        assert_eq!(
            reason(decide(&ctx(), &f, PasteMethod::CtrlV, "x")),
            WithholdReason::ElevatedTarget
        );
        assert!(matches!(
            decide_with(&ctx(), &f, PasteMethod::CtrlV, "x", true),
            PasteDecision::Paste { .. }
        ));
    }

    #[test]
    fn precedence_empty_beats_everything() {
        let mut c = ctx();
        c.is_password = true;
        let mut f = fg();
        f.hwnd = 5;
        assert_eq!(
            reason(decide(&c, &f, PasteMethod::CtrlV, " ")),
            WithholdReason::EmptyText
        );
    }

    #[test]
    fn precedence_password_beats_focus_change() {
        let mut c = ctx();
        c.is_password = true;
        let mut f = fg();
        f.hwnd = 5;
        assert_eq!(
            reason(decide(&c, &f, PasteMethod::CtrlV, "x")),
            WithholdReason::PasswordField
        );
    }

    #[test]
    fn default_methods_for_terminals() {
        for p in [
            "WindowsTerminal.exe",
            "wt.exe",
            "mintty.exe",
            "alacritty.exe",
        ] {
            assert_eq!(
                default_method(p, AppCategory::Other),
                PasteMethod::CtrlShiftV,
                "{p}"
            );
        }
        assert_eq!(
            default_method("wezterm-gui.exe", AppCategory::Terminal),
            PasteMethod::CtrlShiftV
        );
        for p in ["conhost.exe", "cmd.exe", "powershell.exe", "pwsh.exe"] {
            assert_eq!(
                default_method(p, AppCategory::Terminal),
                PasteMethod::ShiftInsert,
                "{p}"
            );
        }
    }

    #[test]
    fn default_method_other_apps_and_paths() {
        assert_eq!(
            default_method("notepad.exe", AppCategory::Other),
            PasteMethod::CtrlV
        );
        assert_eq!(
            default_method("chrome.exe", AppCategory::Browser),
            PasteMethod::CtrlV
        );
        assert_eq!(
            default_method("unknown-term.exe", AppCategory::Terminal),
            PasteMethod::CtrlShiftV
        );
        assert_eq!(
            default_method(
                r"C:\Program Files\PowerShell\7\PWSH.EXE",
                AppCategory::Other
            ),
            PasteMethod::ShiftInsert
        );
        assert!(is_terminal_process("WindowsTerminal.exe"));
        assert!(!is_terminal_process("code.exe"));
    }
}
