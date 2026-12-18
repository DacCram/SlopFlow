//! WASAPI capture endpoint enumeration, Bluetooth/HFP detection and change notifications
//! (work package P1-B).
//!
//! All functions initialise COM (MTA) on the calling thread if needed and tolerate a thread
//! that is already initialised (including as STA).

mod matching;
pub mod render;
mod watcher;

use slopflow_core::EndpointIdentity;
use windows::core::{Interface, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_Device_ContainerId, PKEY_Device_FriendlyName,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eCapture, IAudioClient, IConnector, IDeviceTopology, IMMDevice, IMMDeviceEnumerator, IPart,
    MMDeviceEnumerator, PKEY_AudioEngine_DeviceFormat, DEVICE_STATE_ACTIVE, WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::{
    PropVariantClear, PropVariantToGUID, PropVariantToStringAlloc, PROPVARIANT,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Variant::{VT_BLOB, VT_CLSID};

pub use matching::{classify, find_in};
pub use render::{
    default_render, list_render, set_default_render, OutputAction, OutputGuard, RenderEndpoint,
};
pub use watcher::{EndpointEvent, EndpointWatcher};

#[derive(Debug, thiserror::Error)]
pub enum EndpointError {
    #[error("windows audio API error: {0}")]
    Windows(#[from] windows::core::Error),
    #[error("could not start the endpoint watcher thread")]
    WatcherThread,
}

/// RAII COM initialisation for the current thread (MTA). A thread that is already
/// initialised with another model (`RPC_E_CHANGED_MODE`) is used as is.
pub(crate) struct ComGuard(bool);

impl ComGuard {
    pub(crate) fn init() -> Self {
        // S_OK and S_FALSE (already initialised) both need a matching CoUninitialize.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        ComGuard(hr.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) fn enumerator() -> Result<IMMDeviceEnumerator, EndpointError> {
    Ok(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? })
}

/// Take ownership of a COM-allocated wide string.
pub(crate) fn take_pwstr(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    let s = unsafe { p.to_string().ok() };
    unsafe { CoTaskMemFree(Some(p.0 as *const _)) };
    s
}

fn prop_string(
    store: &windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore,
    key: &PROPERTYKEY,
) -> Option<String> {
    unsafe {
        let mut pv = store.GetValue(key).ok()?;
        let s = PropVariantToStringAlloc(&pv).ok().and_then(take_pwstr);
        let _ = PropVariantClear(&mut pv);
        s
    }
}

fn prop_guid_string(
    store: &windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore,
    key: &PROPERTYKEY,
) -> Option<String> {
    unsafe {
        let mut pv: PROPVARIANT = store.GetValue(key).ok()?;
        let vt = pv.Anonymous.Anonymous.vt;
        let g = if vt == VT_CLSID {
            PropVariantToGUID(&pv).ok()
        } else {
            None
        };
        let _ = PropVariantClear(&mut pv);
        g.map(|g| {
            format!(
                "{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
                g.data1,
                g.data2,
                g.data3,
                g.data4[0],
                g.data4[1],
                g.data4[2],
                g.data4[3],
                g.data4[4],
                g.data4[5],
                g.data4[6],
                g.data4[7]
            )
        })
    }
}

fn sample_rate_from_property(
    store: &windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore,
) -> Option<u32> {
    unsafe {
        let mut pv = store.GetValue(&PKEY_AudioEngine_DeviceFormat).ok()?;
        let inner = &pv.Anonymous.Anonymous;
        let rate = if inner.vt == VT_BLOB {
            let blob = inner.Anonymous.blob;
            if blob.pBlobData.is_null()
                || (blob.cbSize as usize) < std::mem::size_of::<WAVEFORMATEX>()
            {
                None
            } else {
                let w = std::ptr::read_unaligned(blob.pBlobData as *const WAVEFORMATEX);
                {
                    let r = w.nSamplesPerSec;
                    Some(r)
                }
            }
        } else {
            None
        };
        let _ = PropVariantClear(&mut pv);
        rate.filter(|r| *r > 0)
    }
}

fn sample_rate_from_mix_format(device: &IMMDevice) -> Option<u32> {
    unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).ok()?;
        let fmt = client.GetMixFormat().ok()?;
        if fmt.is_null() {
            return None;
        }
        let w = std::ptr::read_unaligned(fmt);
        CoTaskMemFree(Some(fmt as *const _));
        let r = w.nSamplesPerSec;
        Some(r).filter(|r| *r > 0)
    }
}

/// Device id of the audio adapter an endpoint is connected to (contains `BTHENUM` /
/// `BTHHFENUM` for Bluetooth), via the endpoint's device topology.
fn adapter_device_id(device: &IMMDevice) -> Option<String> {
    unsafe {
        let topo: IDeviceTopology = device.Activate(CLSCTX_ALL, None).ok()?;
        let connector: IConnector = topo.GetConnector(0).ok()?;
        if let Some(id) = connector.GetDeviceIdConnectedTo().ok().and_then(take_pwstr) {
            if !id.is_empty() {
                return Some(id);
            }
        }
        // Fallback: connected connector -> its part -> owning topology -> device id.
        let other: IConnector = connector.GetConnectedTo().ok()?;
        let part: IPart = other.cast().ok()?;
        let topo2 = part.GetTopologyObject().ok()?;
        topo2.GetDeviceId().ok().and_then(take_pwstr)
    }
}

pub(crate) fn describe(device: &IMMDevice) -> Option<EndpointIdentity> {
    unsafe {
        let endpoint_id = take_pwstr(device.GetId().ok()?)?;
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let friendly_name = prop_string(&store, &PKEY_Device_FriendlyName).unwrap_or_default();
        let container_id = prop_guid_string(&store, &PKEY_Device_ContainerId);
        let adapter = adapter_device_id(device);
        let (is_bluetooth, is_hands_free) = classify(adapter.as_deref(), &friendly_name);
        let native_sample_rate =
            sample_rate_from_property(&store).or_else(|| sample_rate_from_mix_format(device));
        Some(EndpointIdentity {
            endpoint_id,
            friendly_name,
            container_id,
            is_bluetooth,
            is_hands_free,
            native_sample_rate,
        })
    }
}

/// All active capture endpoints. An empty list (no microphones) is `Ok`.
pub fn list_capture() -> Result<Vec<EndpointIdentity>, EndpointError> {
    let _com = ComGuard::init();
    let en = enumerator()?;
    let mut out = Vec::new();
    unsafe {
        let coll = en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        for i in 0..coll.GetCount()? {
            if let Some(ep) = coll.Item(i).ok().and_then(|d| describe(&d)) {
                out.push(ep);
            }
        }
    }
    Ok(out)
}

/// Re-find `target` among the currently active capture endpoints (see [`find_in`]).
pub fn find(target: &EndpointIdentity) -> Option<EndpointIdentity> {
    let list = list_capture().ok()?;
    find_in(target, &list).map(|i| list[i].clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_capture_does_not_require_devices() {
        // Zero devices or a container without audio services must not panic.
        if let Ok(list) = list_capture() {
            for e in &list {
                assert!(!e.endpoint_id.is_empty());
            }
        }
    }

    #[test]
    fn find_unknown_endpoint_is_none() {
        let t = EndpointIdentity {
            endpoint_id: "no-such-endpoint".into(),
            friendly_name: "No Such Microphone 9000".into(),
            ..Default::default()
        };
        assert!(find(&t).is_none());
    }
}
