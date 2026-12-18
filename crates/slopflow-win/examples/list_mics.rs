//! Prints the active capture endpoints as JSON (check AirPods / Blackwire detection).
//! `cargo run -p slopflow-win --example list_mics`
//!
//! JSON is written by hand (camelCase, same shape as `EndpointIdentity`'s serde form) so the
//! example needs no extra dependency.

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
fn main() {
    match slopflow_win::audio_endpoints::list_capture() {
        Ok(list) => {
            println!("[");
            for (i, e) in list.iter().enumerate() {
                let cid = e.container_id.as_deref().map_or("null".into(), esc);
                let sr = e
                    .native_sample_rate
                    .map_or("null".into(), |r| r.to_string());
                println!(
                    "  {{\"endpointId\": {}, \"friendlyName\": {}, \"containerId\": {}, \"isBluetooth\": {}, \"isHandsFree\": {}, \"nativeSampleRate\": {}}}{}",
                    esc(&e.endpoint_id),
                    esc(&e.friendly_name),
                    cid,
                    e.is_bluetooth,
                    e.is_hands_free,
                    sr,
                    if i + 1 < list.len() { "," } else { "" }
                );
            }
            println!("]");
        }
        Err(e) => {
            eprintln!("failed to list capture endpoints: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("list_mics is Windows-only");
}
