//! `IMMNotificationClient` forwarding capture-endpoint changes over an mpsc channel.
//!
//! The watcher owns a dedicated thread (MTA) that registers the callback, waits, and
//! unregisters on drop, so the handle itself is `Send` and trivially storable in app state.

use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;
use std::thread::JoinHandle;

use windows::core::{implement, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eCapture, EDataFlow, ERole, IMMNotificationClient, IMMNotificationClient_Impl, DEVICE_STATE,
};

use super::{enumerator, ComGuard, EndpointError};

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

#[implement(IMMNotificationClient)]
struct Client {
    tx: Mutex<Sender<EndpointEvent>>,
}

impl Client {
    fn send(&self, ev: EndpointEvent) {
        if let Ok(tx) = self.tx.lock() {
            let _ = tx.send(ev);
        }
    }
}

fn s(p: &PCWSTR) -> String {
    if p.is_null() {
        String::new()
    } else {
        unsafe { p.to_string().unwrap_or_default() }
    }
}

impl IMMNotificationClient_Impl for Client_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, state: DEVICE_STATE) -> windows::core::Result<()> {
        self.send(EndpointEvent::StateChanged {
            id: s(id),
            state: state.0,
        });
        Ok(())
    }
    fn OnDeviceAdded(&self, id: &PCWSTR) -> windows::core::Result<()> {
        self.send(EndpointEvent::Added { id: s(id) });
        Ok(())
    }
    fn OnDeviceRemoved(&self, id: &PCWSTR) -> windows::core::Result<()> {
        self.send(EndpointEvent::Removed { id: s(id) });
        Ok(())
    }
    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        id: &PCWSTR,
    ) -> windows::core::Result<()> {
        if flow == eCapture {
            let id = (!id.is_null()).then(|| s(id));
            self.send(EndpointEvent::DefaultChanged { role: role.0, id });
        }
        Ok(())
    }
    fn OnPropertyValueChanged(
        &self,
        _id: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

/// Live registration; dropping it unregisters the callback and joins the worker thread.
pub struct EndpointWatcher {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl EndpointWatcher {
    /// Start watching. Events are sent on `tx` from an OS callback thread; a closed receiver
    /// is ignored.
    pub fn start(tx: Sender<EndpointEvent>) -> Result<Self, EndpointError> {
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), EndpointError>>();
        let thread = std::thread::Builder::new()
            .name("slopflow-endpoint-watcher".into())
            .spawn(move || {
                let _com = ComGuard::init();
                let setup = (|| {
                    let en = enumerator()?;
                    let client: IMMNotificationClient = Client { tx: Mutex::new(tx) }.into();
                    unsafe { en.RegisterEndpointNotificationCallback(&client)? };
                    Ok::<_, EndpointError>((en, client))
                })();
                match setup {
                    Ok((en, client)) => {
                        let _ = ready_tx.send(Ok(()));
                        // Blocks until Drop signals (or the handle vanishes).
                        let _ = stop_rx.recv();
                        unsafe {
                            let _ = en.UnregisterEndpointNotificationCallback(&client);
                        }
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                    }
                }
            })
            .map_err(|_| EndpointError::WatcherThread)?;
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(EndpointWatcher {
                stop: Some(stop_tx),
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => Err(EndpointError::WatcherThread),
        }
    }
}

impl Drop for EndpointWatcher {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_and_drop_unregisters_cleanly() {
        let (tx, _rx) = mpsc::channel();
        // May legitimately fail where the audio service is unavailable; must not hang/panic.
        if let Ok(w) = EndpointWatcher::start(tx) {
            drop(w);
        }
    }
}
