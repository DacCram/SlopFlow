//! Capture-endpoint change notifications.
//!
//! The real `IMMNotificationClient` implementation needs `#[implement]`, whose generated code
//! refers to the `windows_core` crate by name. That requires a direct `windows-core = "0.61"`
//! dependency in `crates/slopflow-win/Cargo.toml`, which this work package may not add. Until
//! the dependency is approved, `EndpointWatcher::start` returns
//! `EndpointError::WatcherUnavailable`; the public API (event enum, `start(Sender)`, unregister
//! on drop) is final so callers can be written against it. Callers should treat the error as
//! "poll `list_capture` instead".

use std::sync::mpsc::Sender;

use super::EndpointError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndpointEvent {
    Added {
        id: String,
    },
    Removed {
        id: String,
    },
    /// `state` is the raw `DEVICE_STATE_*` bit set (1 = active).
    StateChanged {
        id: String,
        state: u32,
    },
    /// Default *capture* device changed (render-flow changes are not forwarded).
    DefaultChanged {
        role: i32,
        id: Option<String>,
    },
}

/// Live registration; dropping it unregisters the callback.
pub struct EndpointWatcher {
    _private: (),
}

impl EndpointWatcher {
    pub fn start(_tx: Sender<EndpointEvent>) -> Result<Self, EndpointError> {
        Err(EndpointError::WatcherUnavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_reports_unavailable_without_panicking() {
        let (tx, _rx) = std::sync::mpsc::channel();
        assert!(EndpointWatcher::start(tx).is_err());
    }
}
