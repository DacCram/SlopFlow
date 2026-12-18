//! Render (playback) endpoint enumeration and default-device control, plus the pure
//! [`OutputGuard`] decision helper (work package W4).
//!
//! While the AirPods mic is open the headset is in Hands-Free (HFP) mode, its stereo render
//! endpoint disappears and Windows moves the default playback device to another device. Windows
//! does not move it back afterwards; the glue uses [`OutputGuard`] to do that.
//!
//! Note: `lib.rs` gates the whole `audio_endpoints` module on `cfg(windows)`, so the pure
//! [`OutputGuard`] is only compiled (and tested) on Windows even though it makes no OS calls.

#![allow(non_snake_case)] // COM method names in `IPolicyConfig`

use super::{
    adapter_device_id, classify, enumerator, prop_string, take_pwstr, ComGuard, EndpointError,
};
use windows::core::{interface, IUnknown, IUnknown_Vtbl, GUID, HRESULT, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eCommunications, eConsole, eMultimedia, eRender, ERole, IMMDevice, DEVICE_STATE,
    DEVICE_STATE_ACTIVE, DEVICE_STATE_UNPLUGGED, WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, STGM_READ};

/// A playback endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderEndpoint {
    pub endpoint_id: String,
    pub friendly_name: String,
    /// `true` when the endpoint is currently usable (`DEVICE_STATE_ACTIVE`); `false` when it is
    /// temporarily unavailable (unplugged, or Bluetooth stereo while HFP is up).
    pub active: bool,
    pub is_bluetooth: bool,
}

// ---------------------------------------------------------------------------------------------
// Pure decision helper
// ---------------------------------------------------------------------------------------------

/// What the glue should do after a tick of [`OutputGuard::on_mic_closed_tick`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputAction {
    /// Keep polling (or nothing to do).
    Nothing,
    /// Set this endpoint as the default render device (all roles), then stop polling.
    Restore(String),
    /// Stop polling; nothing will be restored.
    GiveUp,
}

/// Remembers the default playback device at dictation start and decides whether to put it back.
///
/// Policy (deliberately conservative): only restore when the remembered endpoint is Bluetooth,
/// is active again, and the current default is NOT Bluetooth (i.e. Windows fell back to the
/// speakers). A default that is still/again Bluetooth (the user chose another headset) or a
/// remembered non-Bluetooth device is never touched.
///
/// Driving: call [`on_mic_open`](Self::on_mic_open) when dictation starts; after the mic closes
/// call [`on_mic_closed_tick`](Self::on_mic_closed_tick) every ~500 ms for up to ~8 s, stopping
/// on `Restore`/`GiveUp`/forgotten state; at the deadline call [`give_up`](Self::give_up).
#[derive(Debug, Default, Clone)]
pub struct OutputGuard {
    remembered: Option<RenderEndpoint>,
}

impl OutputGuard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Id currently remembered, if any.
    pub fn remembered(&self) -> Option<&str> {
        self.remembered.as_ref().map(|r| r.endpoint_id.as_str())
    }

    /// Remember the default render endpoint at dictation start. Ignored while something is
    /// already remembered (a new dictation during the restore window must not overwrite the
    /// original device with the fallback speakers) and when there is no default.
    pub fn on_mic_open(&mut self, default_now: Option<&RenderEndpoint>) {
        if self.remembered.is_none() {
            self.remembered = default_now.cloned();
        }
    }

    /// One poll after the mic closed. `all` is the full [`list_render`] result.
    pub fn on_mic_closed_tick(
        &mut self,
        default_now: Option<&RenderEndpoint>,
        all: &[RenderEndpoint],
    ) -> OutputAction {
        let Some(rem) = self.remembered.as_ref() else {
            return OutputAction::Nothing;
        };
        // Default already is the remembered device: nothing to do, forget.
        if default_now.is_some_and(|d| d.endpoint_id == rem.endpoint_id) {
            self.remembered = None;
            return OutputAction::Nothing;
        }
        // Only ever restore a Bluetooth device after a fallback to a non-Bluetooth one.
        if !rem.is_bluetooth || default_now.is_some_and(|d| d.is_bluetooth) {
            self.remembered = None;
            return OutputAction::GiveUp;
        }
        let back = all
            .iter()
            .any(|e| e.endpoint_id == rem.endpoint_id && e.active);
        if back {
            let id = rem.endpoint_id.clone();
            self.remembered = None;
            OutputAction::Restore(id)
        } else {
            // Not available yet (HFP still tearing down): keep waiting.
            OutputAction::Nothing
        }
    }

    /// Deadline reached: forget the remembered device.
    pub fn give_up(&mut self) {
        self.remembered = None;
    }
}

// ---------------------------------------------------------------------------------------------
// IPolicyConfig (undocumented, stable since Windows 7)
// ---------------------------------------------------------------------------------------------

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

// Only `SetDefaultEndpoint` is used; the other slots exist to keep the vtable layout correct and
// take raw pointers so no type has to be modelled precisely.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn GetMixFormat(&self, device: PCWSTR, format: *mut *mut WAVEFORMATEX) -> HRESULT;
    fn GetDeviceFormat(
        &self,
        device: PCWSTR,
        default: i32,
        format: *mut *mut WAVEFORMATEX,
    ) -> HRESULT;
    fn ResetDeviceFormat(&self, device: PCWSTR) -> HRESULT;
    fn SetDeviceFormat(
        &self,
        device: PCWSTR,
        endpoint_format: *mut WAVEFORMATEX,
        mix_format: *mut WAVEFORMATEX,
    ) -> HRESULT;
    fn GetProcessingPeriod(
        &self,
        device: PCWSTR,
        default: i32,
        default_period: *mut i64,
        min_period: *mut i64,
    ) -> HRESULT;
    fn SetProcessingPeriod(&self, device: PCWSTR, period: *mut i64) -> HRESULT;
    fn GetShareMode(&self, device: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
    fn SetShareMode(&self, device: PCWSTR, mode: *mut core::ffi::c_void) -> HRESULT;
    fn GetPropertyValue(
        &self,
        device: PCWSTR,
        fx: i32,
        key: *const PROPERTYKEY,
        value: *mut PROPVARIANT,
    ) -> HRESULT;
    fn SetPropertyValue(
        &self,
        device: PCWSTR,
        fx: i32,
        key: *const PROPERTYKEY,
        value: *mut PROPVARIANT,
    ) -> HRESULT;
    fn SetDefaultEndpoint(&self, device: PCWSTR, role: ERole) -> HRESULT;
    fn SetEndpointVisibility(&self, device: PCWSTR, visible: i32) -> HRESULT;
}

// ---------------------------------------------------------------------------------------------
// Win32 primitives
// ---------------------------------------------------------------------------------------------

fn describe_render(device: &IMMDevice, active: bool) -> Option<RenderEndpoint> {
    // SAFETY: `device` is a live IMMDevice; the returned PWSTR is freed by `take_pwstr`.
    unsafe {
        let endpoint_id = take_pwstr(device.GetId().ok()?)?;
        let name = device
            .OpenPropertyStore(STGM_READ)
            .ok()
            .and_then(|s| prop_string(&s, &PKEY_Device_FriendlyName))
            .unwrap_or_default();
        // Topology activation can fail for unplugged endpoints; classify falls back to the name.
        let adapter = adapter_device_id(device);
        let (is_bluetooth, _) = classify(adapter.as_deref(), &name);
        Some(RenderEndpoint {
            endpoint_id,
            friendly_name: name,
            active,
            is_bluetooth,
        })
    }
}

/// All render endpoints that are active or unplugged (so a temporarily unavailable AirPods
/// stereo endpoint still shows up with `active == false`).
pub fn list_render() -> Result<Vec<RenderEndpoint>, EndpointError> {
    let _com = ComGuard::init();
    let en = enumerator()?;
    let mut out = Vec::new();
    // SAFETY: plain COM calls on interfaces we own.
    unsafe {
        let coll = en.EnumAudioEndpoints(
            eRender,
            DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0),
        )?;
        for i in 0..coll.GetCount()? {
            let Ok(dev) = coll.Item(i) else { continue };
            let active = dev
                .GetState()
                .map(|s| s == DEVICE_STATE_ACTIVE)
                .unwrap_or(false);
            if let Some(ep) = describe_render(&dev, active) {
                out.push(ep);
            }
        }
    }
    Ok(out)
}

/// The current default render endpoint for the console role, or `None` when there is none.
pub fn default_render() -> Result<Option<RenderEndpoint>, EndpointError> {
    let _com = ComGuard::init();
    let en = enumerator()?;
    // SAFETY: plain COM call; "no default" surfaces as an error which we map to `None`.
    let dev = match unsafe { en.GetDefaultAudioEndpoint(eRender, eConsole) } {
        Ok(d) => d,
        Err(_) => return Ok(None),
    };
    Ok(describe_render(&dev, true))
}

/// Make `endpoint_id` the default render device for the console, multimedia and communications
/// roles. Uses the undocumented `IPolicyConfig`; no elevation required.
pub fn set_default_render(endpoint_id: &str) -> Result<(), EndpointError> {
    let _com = ComGuard::init();
    let wide: Vec<u16> = endpoint_id.encode_utf16().chain(Some(0)).collect();
    // SAFETY: `wide` is NUL-terminated and outlives every call below; the CLSID/IID match the
    // Windows 7+ `IPolicyConfig` vtable declared above.
    unsafe {
        let policy: IPolicyConfig =
            CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)?;
        for role in [eConsole, eMultimedia, eCommunications] {
            policy
                .SetDefaultEndpoint(PCWSTR(wide.as_ptr()), role)
                .ok()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(id: &str, active: bool, bt: bool) -> RenderEndpoint {
        RenderEndpoint {
            endpoint_id: id.into(),
            friendly_name: id.into(),
            active,
            is_bluetooth: bt,
        }
    }

    #[test]
    fn restores_when_airpods_return_and_default_fell_back() {
        let pods = ep("pods", true, true);
        let spk = ep("spk", true, false);
        let mut g = OutputGuard::new();
        g.on_mic_open(Some(&pods));
        // HFP still up: pods inactive.
        let during = [ep("pods", false, true), spk.clone()];
        assert_eq!(
            g.on_mic_closed_tick(Some(&spk), &during),
            OutputAction::Nothing
        );
        let after = [pods.clone(), spk.clone()];
        assert_eq!(
            g.on_mic_closed_tick(Some(&spk), &after),
            OutputAction::Restore("pods".into())
        );
        assert_eq!(g.remembered(), None);
    }

    #[test]
    fn default_unchanged_forgets() {
        let pods = ep("pods", true, true);
        let mut g = OutputGuard::new();
        g.on_mic_open(Some(&pods));
        assert_eq!(
            g.on_mic_closed_tick(Some(&pods), std::slice::from_ref(&pods)),
            OutputAction::Nothing
        );
        assert_eq!(g.remembered(), None);
    }

    #[test]
    fn non_bluetooth_remembered_is_never_restored() {
        let spk = ep("spk", true, false);
        let hp = ep("hp", true, false);
        let mut g = OutputGuard::new();
        g.on_mic_open(Some(&spk));
        assert_eq!(
            g.on_mic_closed_tick(Some(&hp), &[spk, hp.clone()]),
            OutputAction::GiveUp
        );
        assert_eq!(g.remembered(), None);
    }

    #[test]
    fn user_picked_other_bluetooth_device_is_respected() {
        let pods = ep("pods", true, true);
        let buds = ep("buds", true, true);
        let mut g = OutputGuard::new();
        g.on_mic_open(Some(&pods));
        assert_eq!(
            g.on_mic_closed_tick(Some(&buds), &[pods, buds.clone()]),
            OutputAction::GiveUp
        );
    }

    #[test]
    fn second_open_does_not_overwrite_remembered() {
        let pods = ep("pods", true, true);
        let spk = ep("spk", true, false);
        let mut g = OutputGuard::new();
        g.on_mic_open(Some(&pods));
        g.on_mic_open(Some(&spk));
        assert_eq!(g.remembered(), Some("pods"));
    }

    #[test]
    fn no_default_at_open_remembers_nothing() {
        let mut g = OutputGuard::new();
        g.on_mic_open(None);
        assert_eq!(g.remembered(), None);
        assert_eq!(g.on_mic_closed_tick(None, &[]), OutputAction::Nothing);
    }

    #[test]
    fn missing_from_list_keeps_waiting_until_give_up() {
        let pods = ep("pods", true, true);
        let spk = ep("spk", true, false);
        let mut g = OutputGuard::new();
        g.on_mic_open(Some(&pods));
        assert_eq!(
            g.on_mic_closed_tick(Some(&spk), std::slice::from_ref(&spk)),
            OutputAction::Nothing
        );
        g.give_up();
        assert_eq!(g.remembered(), None);
    }

    #[test]
    fn no_default_now_with_pods_back_restores() {
        let pods = ep("pods", true, true);
        let mut g = OutputGuard::new();
        g.on_mic_open(Some(&pods));
        assert_eq!(
            g.on_mic_closed_tick(None, &[pods]),
            OutputAction::Restore("pods".into())
        );
    }

    #[test]
    #[ignore = "needs real audio devices (read-only)"]
    fn smoke_list_and_default_render() {
        let all = list_render().unwrap();
        for e in &all {
            println!("render: {e:?}");
        }
        println!("default: {:?}", default_render().unwrap());
    }
}
