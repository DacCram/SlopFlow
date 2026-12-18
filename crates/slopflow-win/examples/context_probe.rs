//! Waits 3 s (focus the window you want to probe), captures press-time context with a 150 ms
//! budget and prints JSON: text fields as lengths plus their first 40 chars.
//! `cargo run -p slopflow-win --example context_probe`
//!
//! JSON is written by hand so the example needs no extra dependency.

#[cfg(windows)]
fn esc(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

#[cfg(windows)]
fn field(name: &str, v: &Option<String>) -> String {
    match v {
        None => format!("  \"{name}\": null"),
        Some(t) => format!(
            "  \"{name}\": {{ \"chars\": {}, \"first40\": {} }}",
            t.chars().count(),
            esc(&t.chars().take(40).collect::<String>())
        ),
    }
}

#[cfg(windows)]
fn main() {
    eprintln!("focus the target window; capturing in 3 s ...");
    std::thread::sleep(std::time::Duration::from_secs(3));
    let t0 = std::time::Instant::now();
    let raw = slopflow_win::uia::capture_context(150);
    let ms = t0.elapsed().as_millis();
    let Some(r) = raw else {
        println!("{{ \"captured\": false, \"elapsedMs\": {ms} }}");
        return;
    };
    let ctl = r
        .focused_control_type
        .as_deref()
        .map(esc)
        .unwrap_or_else(|| "null".into());
    println!("{{");
    println!("  \"elapsedMs\": {ms},");
    println!("  \"hwnd\": {},", r.hwnd);
    println!("  \"focusHwnd\": {},", r.focus_hwnd);
    println!("  \"processName\": {},", esc(&r.process_name));
    println!("  \"processId\": {},", r.process_id);
    println!("  \"windowTitle\": {},", esc(&r.window_title));
    println!("  \"focusedControlType\": {ctl},");
    println!("  \"isPassword\": {},", r.is_password);
    println!("  \"isElevated\": {},", r.is_elevated);
    println!("{},", field("selectedText", &r.selected_text));
    println!("{},", field("textBeforeCaret", &r.text_before_caret));
    println!("{}", field("textAfterCaret", &r.text_after_caret));
    println!("}}");
}

#[cfg(not(windows))]
fn main() {
    eprintln!("context_probe only runs on Windows");
}
