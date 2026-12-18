//! # slopflow-win
//!
//! Windows platform layer for SlopFlow. Every module is `#[cfg(windows)]`; on other targets
//! the crate is empty so the workspace still builds and `slopflow-core` tests run anywhere.
//!
//! Modules (owners/APIs frozen in AGENTS.md "SlopFlow module map"):
//! * `keyboard`  (P1-A) — the single `WH_KEYBOARD_LL` Caps Lock hook feeding
//!   `slopflow_core::ptt::PttMachine` (docs/DECISIONS.md D-08), an auto-repeat based stuck-key
//!   watchdog, WTS session-lock events, tagged (`SLOPFLOW_INJECTED_TAG`) real-Caps-Lock injection.
//! * `audio_endpoints` (P1-B) — WASAPI capture endpoint enumeration, Bluetooth/HFP detection,
//!   `EndpointIdentity` pinning, `IMMNotificationClient` reconnect events.
//! * `gpu` (P1-C) — `VramProbe` via NVML (runtime-loaded) with DXGI fallback.
//! * `focus` + `clipboard` + `input` (P1-D) — `ForegroundInfo` (fullscreen, elevation,
//!   password focus), clipboard snapshot/restore with history-exclusion formats, paste chords.
//! * `uia` (P1-D value pattern; P2-A context capture + post-paste edit observation).
//! * `process` (lead) — kill-on-close job object for helper processes (cleanup `llama-server`).
//!
//! Status: all of the above are implemented and compiled natively on Windows; UIA context
//! capture is a P2-A stub.

#![cfg_attr(not(windows), allow(unused))]

#[cfg(windows)]
pub mod audio_endpoints;
#[cfg(windows)]
pub mod clipboard;
#[cfg(windows)]
pub mod focus;
#[cfg(windows)]
pub mod gpu;
#[cfg(windows)]
pub mod input;
#[cfg(windows)]
pub mod keyboard;
#[cfg(windows)]
pub mod process;
#[cfg(windows)]
pub mod uia;
