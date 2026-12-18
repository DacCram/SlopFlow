//! Stuck-key watchdog: emits `PttInput::WatchdogTick` every ~100 ms while armed.
//!
//! `physically_down` comes from a caller-supplied probe. With our own hook swallowing the
//! key that must be [`super::KeyboardHook::physically_down`] (the OS cannot see a swallowed
//! key, docs/DECISIONS.md D-08); [`super::is_key_physically_down`] is only valid for keys
//! the hook passes through.

use super::monotonic_ms;
use slopflow_core::contracts::{Millis, PttInput};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

pub const TICK_MS: u64 = 100;

/// "Is the PTT key physically down at `now`?"
pub type KeyProbe = Box<dyn Fn(Millis) -> bool + Send + Sync>;

pub struct Watchdog {
    armed: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Watchdog {
    /// Spawn the helper thread (initially disarmed). `on_tick` is called on that thread and
    /// should just forward the input to the `PttMachine`.
    pub fn new(probe: KeyProbe, on_tick: Box<dyn Fn(PttInput) + Send + Sync>) -> Self {
        let armed = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let (a, s) = (armed.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("slopflow-ptt-watchdog".into())
            .spawn(move || {
                while !s.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(TICK_MS));
                    if a.load(Ordering::Acquire) && !s.load(Ordering::Acquire) {
                        let t = monotonic_ms();
                        on_tick(PttInput::WatchdogTick {
                            t,
                            physically_down: probe(t),
                        });
                    }
                }
            })
            .ok();
        Self {
            armed,
            stop,
            thread,
        }
    }

    /// Start emitting ticks (call when the machine `needs_watchdog()`).
    pub fn arm(&self) {
        self.armed.store(true, Ordering::Release);
    }

    pub fn disarm(&self) {
        self.armed.store(false, Ordering::Release);
    }

    pub fn is_armed(&self) -> bool {
        self.armed.load(Ordering::Acquire)
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn ticks_only_while_armed_and_stops_on_drop() {
        let n = Arc::new(AtomicUsize::new(0));
        let n2 = n.clone();
        let w = Watchdog::new(
            Box::new(|_| false),
            Box::new(move |_| {
                n2.fetch_add(1, Ordering::SeqCst);
            }),
        );
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(n.load(Ordering::SeqCst), 0);
        w.arm();
        std::thread::sleep(Duration::from_millis(450));
        w.disarm();
        let after = n.load(Ordering::SeqCst);
        assert!(after >= 2, "ticks: {after}");
        drop(w);
        let end = n.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(end, n.load(Ordering::SeqCst));
    }
}
