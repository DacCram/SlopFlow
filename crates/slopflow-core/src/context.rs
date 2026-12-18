//! Press-time context policy (work package P2-A). Pure: turns raw facts sampled by
//! `slopflow-win::uia` / `focus` into a [`DictationContext`], deciding what may be captured.
//!
//! Privacy rules, in order of precedence:
//! 1. `!settings.enabled` -> no text fields.
//! 2. Password field focused, private/incognito window, or excluded process -> no text fields.
//! 3. `!settings.capture_nearby_text` -> no text fields.
//!
//! "No text fields" means `selected_text`, `text_before_caret` and `text_after_caret` are all
//! `None`; the identity fields (process, title, flags) are still filled so later stages can see
//! *why* nothing was captured and treat the dictation as sensitive
//! ([`DictationContext::is_sensitive`]).
//!
//! `app_category` is left at its default (`Other`); categorisation is `profiles::categorize`
//! (P2-C) and is applied by the caller.

use crate::contracts::{DictationContext, Millis};
use crate::settings::ContextSettings;

/// Maximum characters kept before the caret (the END of the preceding text).
pub const MAX_BEFORE_CHARS: usize = 400;
/// Maximum characters kept after the caret (the START of the following text).
pub const MAX_AFTER_CHARS: usize = 200;
/// Maximum characters kept of a selection (the start of it).
pub const MAX_SELECTED_CHARS: usize = 1000;

/// Facts sampled at press time by the Windows layer. Every UIA-derived field is optional
/// because UIA can fail, time out, or be unsupported by the target control.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RawContext {
    pub hwnd: u64,
    pub focus_hwnd: u64,
    /// Executable file name as reported by the OS (any case).
    pub process_name: String,
    pub process_id: u32,
    pub window_title: String,
    pub focused_control_type: Option<String>,
    pub is_password: bool,
    pub is_elevated: bool,
    pub selected_text: Option<String>,
    pub text_before_caret: Option<String>,
    pub text_after_caret: Option<String>,
}

/// Heuristic: does this window look like a private/incognito browsing window?
///
/// Based purely on the window title and the (case-insensitive) process name:
/// * Edge (`msedge.exe`): title contains "InPrivate".
/// * Firefox (`firefox.exe`): title contains "Private Browsing".
/// * Chrome / Brave / Vivaldi / Opera / Chromium: title contains "Incognito" or "(Private)" /
///   "Private window".
/// * Unknown/empty process name: all of the above markers are tried.
///
/// Limits: Chrome and Firefox only show the marker in the title in some configurations
/// (e.g. Chrome's title suffix can be hidden, and Firefox shows "Private Browsing" only when the
/// page title is set); Safari-like browsers and Tor Browser are not covered; a page whose own
/// title contains "Incognito" is a false positive (fails safe, i.e. captures less). A browser
/// not listed that uses none of these markers is NOT detected.
pub fn is_private_window(process: &str, title: &str) -> bool {
    let p = process.to_lowercase();
    let t = title.to_lowercase();
    let edge = t.contains("inprivate");
    let firefox = t.contains("private browsing");
    let chromium =
        t.contains("incognito") || t.contains("(private)") || t.contains("private window");
    match p.as_str() {
        "msedge.exe" => edge,
        "firefox.exe" | "librewolf.exe" | "waterfox.exe" => firefox || t.contains("private window"),
        "chrome.exe" | "brave.exe" | "vivaldi.exe" | "opera.exe" | "chromium.exe" => chromium,
        "" => edge || firefox || chromium,
        _ => false,
    }
}

/// Last `max` chars of `s` (cut on a char boundary, so never splits a UTF-8 sequence; Rust
/// chars are Unicode scalar values, so surrogate pairs are never split either).
pub fn clip_tail(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let skip_bytes = s
        .char_indices()
        .nth(n - max)
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    s[skip_bytes..].to_string()
}

/// First `max` chars of `s`, on a char boundary.
pub fn clip_head(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => s[..i].to_string(),
        None => s.to_string(),
    }
}

fn non_empty(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

/// Apply the privacy policy and clipping, producing the [`DictationContext`].
pub fn build(raw: RawContext, settings: &ContextSettings, now: Millis) -> DictationContext {
    let process_name = raw.process_name.to_lowercase();
    let is_excluded = settings
        .excluded_processes
        .iter()
        .any(|e| e.trim().eq_ignore_ascii_case(&process_name));
    let is_private = is_private_window(&process_name, &raw.window_title);
    let allow_text = settings.enabled
        && settings.capture_nearby_text
        && !raw.is_password
        && !is_private
        && !is_excluded;
    let (selected_text, text_before_caret, text_after_caret) = if allow_text {
        (
            raw.selected_text
                .map(|s| clip_head(&s, MAX_SELECTED_CHARS))
                .and_then(non_empty),
            raw.text_before_caret
                .map(|s| clip_tail(&s, MAX_BEFORE_CHARS))
                .and_then(non_empty),
            raw.text_after_caret
                .map(|s| clip_head(&s, MAX_AFTER_CHARS))
                .and_then(non_empty),
        )
    } else {
        (None, None, None)
    };
    DictationContext {
        hwnd: raw.hwnd,
        focus_hwnd: raw.focus_hwnd,
        process_name,
        process_id: raw.process_id,
        window_title: raw.window_title,
        app_category: Default::default(),
        focused_control_type: raw.focused_control_type,
        is_password: raw.is_password,
        is_private,
        is_elevated: raw.is_elevated,
        is_excluded,
        selected_text,
        text_before_caret,
        text_after_caret,
        captured_at: now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw() -> RawContext {
        RawContext {
            hwnd: 10,
            focus_hwnd: 11,
            process_name: "Code.EXE".into(),
            process_id: 42,
            window_title: "main.rs - SlopFlow".into(),
            focused_control_type: Some("Document".into()),
            is_password: false,
            is_elevated: false,
            selected_text: Some("sel".into()),
            text_before_caret: Some("before".into()),
            text_after_caret: Some("after".into()),
        }
    }

    fn no_text(c: &DictationContext) -> bool {
        c.selected_text.is_none() && c.text_before_caret.is_none() && c.text_after_caret.is_none()
    }

    #[test]
    fn password_field_captures_no_text() {
        let mut r = raw();
        r.is_password = true;
        let c = build(r, &ContextSettings::default(), 5);
        assert!(c.is_password && c.is_sensitive());
        assert!(no_text(&c));
    }

    #[test]
    fn excluded_process_captures_no_text_case_insensitive() {
        let mut r = raw();
        r.process_name = "KeePassXC.exe".into();
        let c = build(r, &ContextSettings::default(), 5);
        assert!(c.is_excluded && c.is_sensitive());
        assert!(no_text(&c));
        assert_eq!(c.process_name, "keepassxc.exe");
    }

    #[test]
    fn excluded_entry_with_mixed_case_and_spaces_still_matches() {
        let s = ContextSettings {
            excluded_processes: vec![" Secret.EXE ".into()],
            ..Default::default()
        };
        let mut r = raw();
        r.process_name = "secret.exe".into();
        assert!(build(r, &s, 0).is_excluded);
    }

    #[test]
    fn private_window_captures_no_text() {
        let mut r = raw();
        r.process_name = "msedge.exe".into();
        r.window_title = "Bank - InPrivate - Microsoft Edge".into();
        let c = build(r, &ContextSettings::default(), 5);
        assert!(c.is_private && c.is_sensitive());
        assert!(no_text(&c));
    }

    #[test]
    fn disabled_context_captures_no_text_but_keeps_identity() {
        let s = ContextSettings {
            enabled: false,
            ..Default::default()
        };
        let c = build(raw(), &s, 99);
        assert!(no_text(&c));
        assert_eq!(c.process_id, 42);
        assert_eq!(c.window_title, "main.rs - SlopFlow");
        assert_eq!(c.captured_at, 99);
        assert!(!c.is_sensitive());
    }

    #[test]
    fn nearby_text_off_captures_no_text() {
        let s = ContextSettings {
            capture_nearby_text: false,
            ..Default::default()
        };
        assert!(no_text(&build(raw(), &s, 0)));
    }

    #[test]
    fn normal_context_keeps_text_and_lowercases_process() {
        let c = build(raw(), &ContextSettings::default(), 7);
        assert_eq!(c.process_name, "code.exe");
        assert_eq!(c.selected_text.as_deref(), Some("sel"));
        assert_eq!(c.text_before_caret.as_deref(), Some("before"));
        assert_eq!(c.text_after_caret.as_deref(), Some("after"));
        assert_eq!(c.focused_control_type.as_deref(), Some("Document"));
        assert!(!c.is_sensitive());
    }

    #[test]
    fn password_wins_even_if_text_present_and_flags_survive() {
        let mut r = raw();
        r.is_password = true;
        r.is_elevated = true;
        let c = build(r, &ContextSettings::default(), 1);
        assert!(c.is_elevated && c.is_password);
        assert!(no_text(&c));
    }

    #[test]
    fn private_title_heuristics() {
        assert!(is_private_window("msedge.exe", "x - InPrivate"));
        assert!(is_private_window("MSEdge.exe", "x - inprivate"));
        assert!(is_private_window(
            "firefox.exe",
            "Mozilla Firefox Private Browsing"
        ));
        assert!(is_private_window(
            "chrome.exe",
            "New Tab - Google Chrome (Incognito)"
        ));
        assert!(is_private_window("brave.exe", "New Tab - Brave (Private)"));
        assert!(is_private_window("", "Something - InPrivate"));
    }

    #[test]
    fn private_heuristic_does_not_cross_browsers_or_apps() {
        assert!(!is_private_window("chrome.exe", "x - InPrivate"));
        assert!(!is_private_window("notepad.exe", "Incognito notes.txt"));
        assert!(!is_private_window("msedge.exe", "Microsoft Edge"));
        assert!(!is_private_window("firefox.exe", "Mozilla Firefox"));
    }

    #[test]
    fn clips_before_to_last_400_chars() {
        let mut r = raw();
        let long: String = (0..1000)
            .map(|i| char::from(b'a' + (i % 26) as u8))
            .collect();
        r.text_before_caret = Some(long.clone());
        let c = build(r, &ContextSettings::default(), 0);
        let b = c.text_before_caret.unwrap();
        assert_eq!(b.chars().count(), 400);
        assert!(long.ends_with(&b));
    }

    #[test]
    fn clips_after_to_first_200_chars() {
        let mut r = raw();
        let long: String = (0..1000)
            .map(|i| char::from(b'a' + (i % 26) as u8))
            .collect();
        r.text_after_caret = Some(long.clone());
        let a = build(r, &ContextSettings::default(), 0)
            .text_after_caret
            .unwrap();
        assert_eq!(a.chars().count(), 200);
        assert!(long.starts_with(&a));
    }

    #[test]
    fn clipping_never_splits_multibyte_or_astral_chars() {
        // 4-byte emoji and 2-byte chars; clip points land mid-sequence in byte terms.
        let s: String = "\u{1F600}\u{e9}".repeat(500);
        let t = clip_tail(&s, 401);
        let h = clip_head(&s, 201);
        assert_eq!(t.chars().count(), 401);
        assert_eq!(h.chars().count(), 201);
        assert!(std::str::from_utf8(t.as_bytes()).is_ok());
        assert!(s.ends_with(&t) && s.starts_with(&h));
    }

    #[test]
    fn short_and_empty_text_handled() {
        assert_eq!(clip_tail("abc", 400), "abc");
        assert_eq!(clip_head("abc", 0), "");
        assert_eq!(clip_tail("abc", 0), "");
        let mut r = raw();
        r.text_before_caret = Some(String::new());
        assert!(build(r, &ContextSettings::default(), 0)
            .text_before_caret
            .is_none());
    }

    #[test]
    fn selected_text_is_capped() {
        let mut r = raw();
        r.selected_text = Some("x".repeat(5000));
        let c = build(r, &ContextSettings::default(), 0);
        assert_eq!(c.selected_text.unwrap().chars().count(), MAX_SELECTED_CHARS);
    }
}
