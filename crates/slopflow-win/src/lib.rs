//! # slopflow-win
//!
//! Windows platform layer for SlopFlow. Every module is `#[cfg(windows)]`; on other targets
//! the crate is empty so the workspace still builds and `slopflow-core` tests run anywhere.
//!
//! Planned modules (owners/APIs frozen in AGENTS.md "SlopFlow module map"):
//! * `keyboard`  (P1-A) — optional dedicated `WH_KEYBOARD_LL` Caps Lock hook feeding
//!   `slopflow_core::ptt::PttMachine`, `GetAsyncKeyState` watchdog, WTS session-lock events,
//!   tagged (`SLOPFLOW_INJECTED_TAG`) real-Caps-Lock injection. NOTE: Handy's `handy-keys`
//!   already blocks a bare `capslock` binding via its own LL hook (docs/HANDY_AUDIT.md §1);
//!   P1-A must decide reuse vs. own hook on real hardware.
//! * `audio_endpoints` (P1-B) — WASAPI capture endpoint enumeration, Bluetooth/HFP detection,
//!   `EndpointIdentity` pinning, `IMMNotificationClient` reconnect events.
//! * `gpu` (P1-C) — `VramProbe` via NVML (runtime-loaded) with DXGI fallback.
//! * `focus` + `clipboard` + `input` (P1-D) — `ForegroundInfo` (fullscreen, elevation,
//!   password focus), clipboard snapshot/restore with history-exclusion formats, paste chords.
//! * `uia` (P1-D value pattern; P2-A context capture + post-paste edit observation).
//!
//! Status: `gpu` (P1-C), `keyboard` (P1-A), `focus`/`clipboard`/`input`/`uia` (P1-D; UIA context
//! capture is a P2-A stub) implemented and compiled natively on Windows;
//! the other modules are still planned (see docs/PROGRESS.md).

#![cfg_attr(not(windows), allow(unused))]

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
pub mod uia;
