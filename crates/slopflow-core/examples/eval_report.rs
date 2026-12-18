//! Usage: `cargo run -p slopflow-core --example eval_report -- samples.jsonl`
//! Reads one `EvalSample` JSON object per line and prints `EvalMetrics` as JSON.

use slopflow_core::eval::{compute, EvalSample};

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: eval_report <samples.jsonl>");
        std::process::exit(2);
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("cannot read {path}: {e}");
            std::process::exit(1);
        }
    };
    let mut samples = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<EvalSample>(line) {
            Ok(s) => samples.push(s),
            Err(e) => {
                eprintln!("line {}: {e}", i + 1);
                std::process::exit(1);
            }
        }
    }
    let metrics = compute(&samples);
    println!("{}", serde_json::to_string_pretty(&metrics).unwrap());
}
