//! Per-app profiles (work package P2-C).
//!
//! * [`builtin_profiles`] — the read-only profiles that ship with SlopFlow.
//! * [`match_profile`] — pick the profile for a foreground window.
//! * [`categorize`] — category of a window using the built-ins only.
//!
//! Matching semantics: a profile's matchers are `process_names` (exe names, compared
//! case-insensitively, path and `.exe` suffix ignored) and `title_contains` (case-insensitive
//! substrings). A non-empty list must match; when both lists are non-empty BOTH must match
//! (AND). A profile with no usable matcher never matches. Specificity: process+title (3) >
//! process only (2) > title only (1). Ties: user profile beats built-in, then list order.
//! Browser-title profiles (Gmail, Google Docs, ChatGPT...) therefore list the browser
//! processes as well, so they outrank the plain `Browser` profile.

use std::sync::OnceLock;

use crate::contracts::{AppCategory, AppProfile, CleanupLevel, ForegroundInfo, PasteMethod};
use crate::paste;

const BROWSERS: &[&str] = &[
    "chrome", "msedge", "firefox", "brave", "arc", "vivaldi", "opera",
];

const MODERN_TERMINALS: &[&str] = &[
    "windowsterminal",
    "wt",
    "mintty",
    "alacritty",
    "wezterm-gui",
    "wezterm",
    "kitty",
    "tabby",
    "hyper",
    "terminus",
    "putty",
];

const LEGACY_CONSOLES: &[&str] = &[
    "conhost",
    "cmd",
    "powershell",
    "pwsh",
    "openconsole",
    "bash",
    "wsl",
    "wslhost",
];

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn exe_list(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| format!("{s}.exe")).collect()
}

fn base(id: &str, name: &str, category: AppCategory) -> AppProfile {
    AppProfile {
        id: id.into(),
        name: name.into(),
        process_names: vec![],
        title_contains: vec![],
        category,
        cleanup_level: None,
        literal: false,
        quality_override: None,
        paste_method: None,
        learning: true,
        context_capture: true,
        trailing_space: false,
        builtin: true,
    }
}

/// The built-in profiles (all `builtin = true`). Order is the tie-break order.
pub fn builtin_profiles() -> Vec<AppProfile> {
    let mut v = Vec::new();

    let mut chat = base("builtin-chat", "Chat", AppCategory::Chat);
    chat.process_names = exe_list(&[
        "discord", "slack", "ms-teams", "teams", "whatsapp", "telegram", "signal",
    ]);
    chat.trailing_space = true;
    v.push(chat);

    let mut email = base("builtin-email", "Email", AppCategory::Email);
    email.process_names = exe_list(&["outlook", "olk", "thunderbird"]);
    email.trailing_space = true;
    v.push(email);

    let mut web_mail = base("builtin-email-web", "Web mail", AppCategory::Email);
    web_mail.process_names = exe_list(BROWSERS);
    web_mail.title_contains = strings(&["Gmail", "Outlook"]);
    web_mail.trailing_space = true;
    v.push(web_mail);

    let mut docs = base("builtin-docs", "Documents", AppCategory::Docs);
    docs.process_names = exe_list(&["winword", "notion", "obsidian"]);
    docs.trailing_space = true;
    v.push(docs);

    let mut web_docs = base("builtin-docs-web", "Web documents", AppCategory::Docs);
    web_docs.process_names = exe_list(BROWSERS);
    web_docs.title_contains = strings(&["Google Docs"]);
    web_docs.trailing_space = true;
    v.push(web_docs);

    let mut code = base("builtin-code", "Code editor", AppCategory::CodeEditor);
    code.process_names = exe_list(&[
        "code",
        "cursor",
        "devenv",
        "idea64",
        "pycharm64",
        "zed",
        "sublime_text",
        "notepad++",
    ]);
    code.literal = true;
    v.push(code);

    let mut term = base("builtin-terminal", "Terminal", AppCategory::Terminal);
    term.process_names = exe_list(MODERN_TERMINALS);
    term.literal = true;
    term.paste_method = Some(PasteMethod::CtrlShiftV);
    v.push(term);

    let mut console = base("builtin-console", "Console", AppCategory::Terminal);
    console.process_names = exe_list(LEGACY_CONSOLES);
    console.literal = true;
    console.paste_method = Some(PasteMethod::ShiftInsert);
    v.push(console);

    let mut ai_app = base("builtin-ai-app", "AI assistant app", AppCategory::AiPrompt);
    ai_app.process_names = exe_list(&["claude", "chatgpt"]);
    ai_app.trailing_space = true;
    v.push(ai_app);

    let mut ai_web = base(
        "builtin-ai-web",
        "AI assistant (web)",
        AppCategory::AiPrompt,
    );
    ai_web.process_names = exe_list(BROWSERS);
    ai_web.title_contains = strings(&["ChatGPT", "Claude", "Gemini"]);
    ai_web.trailing_space = true;
    v.push(ai_web);

    let mut browser = base("builtin-browser", "Browser", AppCategory::Browser);
    browser.process_names = exe_list(&["chrome", "msedge", "firefox", "brave", "arc"]);
    v.push(browser);

    v
}

/// Lower-case base name without directory and without a trailing `.exe`.
fn norm_exe(name: &str) -> String {
    let base = name.rsplit(['\\', '/']).next().unwrap_or("").trim();
    let lower = base.to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_string()
}

/// Specificity of `p` for `fg`: 0 = no match, 1 = title, 2 = process, 3 = process + title.
fn specificity(p: &AppProfile, fg: &ForegroundInfo) -> u8 {
    let procs: Vec<String> = p
        .process_names
        .iter()
        .map(|s| norm_exe(s))
        .filter(|s| !s.is_empty())
        .collect();
    let titles: Vec<String> = p
        .title_contains
        .iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    if procs.is_empty() && titles.is_empty() {
        return 0;
    }
    let proc_ok = if procs.is_empty() {
        None
    } else {
        let me = norm_exe(&fg.process_name);
        Some(!me.is_empty() && procs.contains(&me))
    };
    let title_ok = if titles.is_empty() {
        None
    } else {
        let t = fg.window_title.to_lowercase();
        Some(titles.iter().any(|s| t.contains(s.as_str())))
    };
    match (proc_ok, title_ok) {
        (Some(true), Some(true)) => 3,
        (Some(true), None) => 2,
        (None, Some(true)) => 1,
        _ => 0,
    }
}

/// Most specific profile for the foreground window, or `None`.
pub fn match_profile<'a>(
    profiles: &'a [AppProfile],
    fg: &ForegroundInfo,
) -> Option<&'a AppProfile> {
    let mut best: Option<(&AppProfile, u8)> = None;
    for p in profiles {
        let s = specificity(p, fg);
        if s == 0 {
            continue;
        }
        let better = match best {
            None => true,
            Some((b, bs)) => s > bs || (s == bs && b.builtin && !p.builtin),
        };
        if better {
            best = Some((p, s));
        }
    }
    best.map(|(p, _)| p)
}

fn builtin_cache() -> &'static [AppProfile] {
    static CACHE: OnceLock<Vec<AppProfile>> = OnceLock::new();
    CACHE.get_or_init(builtin_profiles)
}

/// Category of a window according to the built-in profiles (terminal fallback via
/// [`paste::is_terminal_process`]), else `Other`.
pub fn categorize(process_name: &str, window_title: &str) -> AppCategory {
    let fg = ForegroundInfo {
        process_name: process_name.into(),
        window_title: window_title.into(),
        ..Default::default()
    };
    if let Some(p) = match_profile(builtin_cache(), &fg) {
        return p.category;
    }
    if paste::is_terminal_process(process_name) {
        return AppCategory::Terminal;
    }
    AppCategory::Other
}

/// Convenience for tests and the UI: does this profile ask for conservative cleanup?
pub fn effective_cleanup(p: &AppProfile, global: CleanupLevel) -> CleanupLevel {
    p.cleanup_level.unwrap_or(global)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fg(process: &str, title: &str) -> ForegroundInfo {
        ForegroundInfo {
            process_name: process.into(),
            window_title: title.into(),
            ..Default::default()
        }
    }

    fn user(id: &str, procs: &[&str], titles: &[&str], cat: AppCategory) -> AppProfile {
        AppProfile {
            id: id.into(),
            name: id.into(),
            process_names: strings(procs),
            title_contains: strings(titles),
            category: cat,
            cleanup_level: None,
            literal: false,
            quality_override: None,
            paste_method: None,
            learning: true,
            context_capture: true,
            trailing_space: false,
            builtin: false,
        }
    }

    fn cat(p: &str, t: &str) -> AppCategory {
        categorize(p, t)
    }

    #[test]
    fn all_builtins_flagged_and_unique() {
        let b = builtin_profiles();
        assert!(b.iter().all(|p| p.builtin));
        let mut ids: Vec<_> = b.iter().map(|p| p.id.clone()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), b.len());
        assert!(b
            .iter()
            .all(|p| p.process_names.iter().all(|n| n.ends_with(".exe"))));
    }

    #[test]
    fn chat_apps() {
        for p in [
            "Discord.exe",
            "slack.exe",
            "ms-teams.exe",
            "Teams.exe",
            "WhatsApp.exe",
            "telegram.exe",
            "signal.exe",
        ] {
            assert_eq!(cat(p, "x"), AppCategory::Chat, "{p}");
        }
    }

    #[test]
    fn email_desktop_and_web() {
        assert_eq!(cat("olk.exe", "Inbox"), AppCategory::Email);
        assert_eq!(cat("thunderbird.exe", ""), AppCategory::Email);
        assert_eq!(
            cat("chrome.exe", "Inbox (3) - me@x.com - Gmail"),
            AppCategory::Email
        );
        assert_eq!(cat("msedge.exe", "Mail - Outlook"), AppCategory::Email);
    }

    #[test]
    fn docs_desktop_and_web() {
        assert_eq!(cat("WINWORD.EXE", "Doc1"), AppCategory::Docs);
        assert_eq!(cat("obsidian.exe", ""), AppCategory::Docs);
        assert_eq!(cat("firefox.exe", "Plan - Google Docs"), AppCategory::Docs);
    }

    #[test]
    fn code_editors_are_literal() {
        let b = builtin_profiles();
        for p in [
            "code.exe",
            "cursor.exe",
            "devenv.exe",
            "idea64.exe",
            "zed.exe",
            "notepad++.exe",
        ] {
            let m = match_profile(&b, &fg(p, "")).unwrap();
            assert_eq!(m.category, AppCategory::CodeEditor, "{p}");
            assert!(m.literal);
        }
    }

    #[test]
    fn terminals_use_terminal_paste_methods() {
        let b = builtin_profiles();
        for p in [
            "WindowsTerminal.exe",
            "alacritty.exe",
            "cmd.exe",
            "pwsh.exe",
            "wsl.exe",
        ] {
            let m = match_profile(&b, &fg(p, "")).unwrap();
            assert_eq!(m.category, AppCategory::Terminal, "{p}");
            assert!(m.literal);
            assert_eq!(
                m.paste_method,
                Some(paste::default_method(p, AppCategory::Terminal)),
                "{p}"
            );
        }
    }

    #[test]
    fn every_builtin_terminal_is_a_paste_terminal() {
        for p in builtin_profiles()
            .iter()
            .filter(|p| p.category == AppCategory::Terminal)
        {
            for n in &p.process_names {
                assert!(paste::is_terminal_process(n), "{n}");
                assert_eq!(
                    Some(paste::default_method(n, AppCategory::Terminal)),
                    p.paste_method
                );
            }
        }
    }

    #[test]
    fn ai_prompt_app_and_web() {
        assert_eq!(cat("claude.exe", "Claude"), AppCategory::AiPrompt);
        assert_eq!(cat("chatgpt.exe", ""), AppCategory::AiPrompt);
        assert_eq!(
            cat("chrome.exe", "ChatGPT - New chat"),
            AppCategory::AiPrompt
        );
        assert_eq!(cat("msedge.exe", "Gemini"), AppCategory::AiPrompt);
    }

    #[test]
    fn plain_browser() {
        for p in [
            "chrome.exe",
            "msedge.exe",
            "firefox.exe",
            "brave.exe",
            "arc.exe",
        ] {
            assert_eq!(cat(p, "Some page"), AppCategory::Browser, "{p}");
        }
    }

    #[test]
    fn process_plus_title_beats_process() {
        let b = builtin_profiles();
        let m = match_profile(&b, &fg("chrome.exe", "Gmail")).unwrap();
        assert_eq!(m.id, "builtin-email-web");
    }

    #[test]
    fn process_beats_title_only() {
        let ps = vec![
            user("t", &[], &["report"], AppCategory::Docs),
            user("p", &["chrome.exe"], &[], AppCategory::Browser),
        ];
        let m = match_profile(&ps, &fg("chrome.exe", "Quarterly report")).unwrap();
        assert_eq!(m.id, "p");
    }

    #[test]
    fn user_beats_builtin_at_equal_specificity() {
        let mut ps = builtin_profiles();
        ps.push(user("mine", &["discord.exe"], &[], AppCategory::Docs));
        let m = match_profile(&ps, &fg("discord.exe", "")).unwrap();
        assert_eq!(m.id, "mine");
        // Order must not matter.
        ps.rotate_right(1);
        assert_eq!(
            match_profile(&ps, &fg("discord.exe", "")).unwrap().id,
            "mine"
        );
    }

    #[test]
    fn builtin_beats_nothing_less_specific_user() {
        let mut ps = builtin_profiles();
        ps.push(user("title", &[], &["gmail"], AppCategory::Chat));
        let m = match_profile(&ps, &fg("chrome.exe", "Gmail")).unwrap();
        assert_eq!(m.id, "builtin-email-web");
    }

    #[test]
    fn empty_matchers_never_match() {
        let ps = vec![
            user("empty", &[], &[], AppCategory::Chat),
            user("blank", &[" "], &[""], AppCategory::Chat),
        ];
        assert!(match_profile(&ps, &fg("", "")).is_none());
        assert!(match_profile(&ps, &fg("discord.exe", "hello")).is_none());
    }

    #[test]
    fn both_matchers_must_match() {
        let ps = vec![user("both", &["chrome.exe"], &["wiki"], AppCategory::Docs)];
        assert!(match_profile(&ps, &fg("chrome.exe", "news")).is_none());
        assert!(match_profile(&ps, &fg("firefox.exe", "wiki")).is_none());
        assert!(match_profile(&ps, &fg("chrome.exe", "Wikipedia")).is_some());
    }

    #[test]
    fn matching_is_case_and_path_insensitive() {
        let b = builtin_profiles();
        let m = match_profile(&b, &fg("C:\\Program Files\\Slack\\SLACK.EXE", "")).unwrap();
        assert_eq!(m.category, AppCategory::Chat);
        // A profile written without ".exe" also works.
        let ps = vec![user("x", &["Foo"], &[], AppCategory::Docs)];
        assert!(match_profile(&ps, &fg("foo.exe", "")).is_some());
    }

    #[test]
    fn unknown_app_is_other() {
        assert_eq!(cat("calc.exe", "Calculator"), AppCategory::Other);
        assert_eq!(cat("", ""), AppCategory::Other);
        assert!(match_profile(&builtin_profiles(), &fg("calc.exe", "")).is_none());
    }

    #[test]
    fn categorize_falls_back_to_paste_terminal_list() {
        assert_eq!(cat("kitty.exe", ""), AppCategory::Terminal);
    }

    #[test]
    fn effective_cleanup_prefers_profile() {
        let mut p = user("c", &["a.exe"], &[], AppCategory::Other);
        assert_eq!(
            effective_cleanup(&p, CleanupLevel::Polished),
            CleanupLevel::Polished
        );
        p.cleanup_level = Some(CleanupLevel::Light);
        assert_eq!(
            effective_cleanup(&p, CleanupLevel::Polished),
            CleanupLevel::Light
        );
    }

    #[test]
    fn builtins_roundtrip_json() {
        let b = builtin_profiles();
        let s = serde_json::to_string(&b).unwrap();
        let back: Vec<AppProfile> = serde_json::from_str(&s).unwrap();
        assert_eq!(b, back);
    }
}
