//! Stuck-key watchdog: emits `PttInput::WatchdogTick` every ~100 ms while armed.

use super::{is_key_physically_down, monotonic_ms};
use slopflow_core::contracts::PttInput;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

pub const TICK_MS: u64 = 100;

pub struct Watchdog {
    armed: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Watchdog {
    /// Spawn the helper thread (initially disarmed). `on_tick` is called on that thread and
    /// should just forward the input to the `PttMachine`.
    pub fn new(vk: u32, on_tick: Box<dyn Fn(PttInput) + Send + Sync>) -> Self {
        let armed = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let (a, s) = (armed.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("slopflow-ptt-watchdog".into())
            .spawn(move || {
                while !s.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(TICK_MS));
                    if a.load(Ordering::Acquire) && !s.load(Ordering::Acquire) {
                        on_tick(PttInput::WatchdogTick {
                            t: monotonic_ms(),
                            physically_down: is_key_physically_down(vk),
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
        // vk 0 is never "down"; only reads key state, injects nothing.
        let w = Watchdog::new(
            0,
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
