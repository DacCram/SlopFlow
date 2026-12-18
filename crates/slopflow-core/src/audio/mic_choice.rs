//! Which capture device a dictation opens, and which mic profile (conditioning + VAD preset)
//! that device gets. Pure: the glue passes the device names the recorder enumerates.
//!
//! Order: the wired mic when "prefer wired for dictation" is on and it is plugged in; the
//! mic the user picked in Handy; the AirPods; the wired mic; any other real mic. Virtual
//! capture devices (Steam Streaming Microphone, VB-Cable, Voicemeeter, ...) are never
//! chosen automatically: Windows sometimes makes one the default, and it records silence.

use crate::contracts::MicProfile;

/// What the choice depends on besides the device list.
#[derive(Debug, Clone, Default)]
pub struct MicChoiceInputs<'a> {
    /// Device the user picked in Handy's microphone menu (`None` = system default).
    pub selected: Option<&'a str>,
    /// Remembered AirPods / wired endpoint names from SlopFlow settings.
    pub airpods_name: Option<&'a str>,
    pub wired_name: Option<&'a str>,
    pub prefer_wired: bool,
    pub skip_virtual: bool,
}

/// Lower-case name fragments of software (virtual) capture devices.
const VIRTUAL: &[&str] = &[
    "steam streaming",
    "vb-audio",
    "cable output",
    "voicemeeter",
    "virtual",
    "obs-camera",
    "wo mic",
    "droidcam",
    "camo",
];

pub fn is_virtual(name: &str) -> bool {
    let n = name.to_lowercase();
    VIRTUAL.iter().any(|v| n.contains(v))
}

pub fn is_airpods(name: &str, remembered: Option<&str>) -> bool {
    remembered.is_some_and(|r| r == name) || name.to_lowercase().contains("airpods")
}

/// Wired USB headset mics (the user's Plantronics Blackwire, and similar).
pub fn is_wired(name: &str, remembered: Option<&str>) -> bool {
    if remembered.is_some_and(|r| r == name) {
        return true;
    }
    let n = name.to_lowercase();
    ["blackwire", "plantronics", "poly ", "jabra", "usb"]
        .iter()
        .any(|w| n.contains(w))
}

/// Profile for a device name.
pub fn profile_of(name: &str, inp: &MicChoiceInputs) -> MicProfile {
    if is_airpods(name, inp.airpods_name) {
        MicProfile::AirPodsHfp
    } else if is_wired(name, inp.wired_name) {
        MicProfile::WiredUsbWideband
    } else {
        MicProfile::Generic
    }
}

/// Index into `names` of the device to open, with its profile. `None` only when no
/// acceptable device exists (then Handy's system-default behaviour applies).
pub fn choose(names: &[&str], inp: &MicChoiceInputs) -> Option<(usize, MicProfile)> {
    let usable = |n: &&str| !(inp.skip_virtual && is_virtual(n));
    let find = |pred: &dyn Fn(&str) -> bool| {
        names
            .iter()
            .position(|n| usable(n) && pred(n))
            .map(|i| (i, profile_of(names[i], inp)))
    };
    let wired = |n: &str| is_wired(n, inp.wired_name) && !is_airpods(n, inp.airpods_name);
    if inp.prefer_wired {
        if let Some(hit) = find(&wired) {
            return Some(hit);
        }
    }
    if let Some(sel) = inp.selected {
        // A virtual device the user picked on purpose is still honoured.
        if let Some(i) = names.iter().position(|n| *n == sel) {
            return Some((i, profile_of(names[i], inp)));
        }
    }
    find(&|n| is_airpods(n, inp.airpods_name))
        .or_else(|| find(&wired))
        .or_else(|| find(&|_| true))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AIRPODS: &str = "Headset (2- AirPods Pro)";
    const BLACKWIRE: &str = "Headset Microphone (Plantronics Blackwire 3220 Series)";
    const STEAM: &str = "Microphone (Steam Streaming Microphone)";
    const REALTEK: &str = "Microphone (Realtek(R) Audio)";

    fn base() -> MicChoiceInputs<'static> {
        MicChoiceInputs {
            skip_virtual: true,
            ..Default::default()
        }
    }

    #[test]
    fn never_falls_back_to_a_virtual_mic() {
        let names = [STEAM, AIRPODS];
        assert_eq!(choose(&names, &base()), Some((1, MicProfile::AirPodsHfp)));
        assert_eq!(
            choose(&[STEAM, REALTEK], &base()),
            Some((1, MicProfile::Generic))
        );
        assert_eq!(choose(&[STEAM], &base()), None);
    }

    #[test]
    fn honours_the_users_pick_even_if_virtual() {
        let mut i = base();
        i.selected = Some(STEAM);
        assert_eq!(
            choose(&[AIRPODS, STEAM], &i),
            Some((1, MicProfile::Generic))
        );
    }

    #[test]
    fn selected_device_missing_falls_back_without_forgetting() {
        let mut i = base();
        i.selected = Some(BLACKWIRE);
        assert_eq!(
            choose(&[STEAM, AIRPODS], &i),
            Some((1, MicProfile::AirPodsHfp))
        );
    }

    #[test]
    fn prefer_wired_wins_when_plugged_in() {
        let mut i = base();
        i.prefer_wired = true;
        i.selected = Some(AIRPODS);
        let names = [AIRPODS, BLACKWIRE];
        assert_eq!(choose(&names, &i), Some((1, MicProfile::WiredUsbWideband)));
        assert_eq!(choose(&[AIRPODS], &i), Some((0, MicProfile::AirPodsHfp)));
    }

    #[test]
    fn profile_follows_the_device() {
        let mut i = base();
        i.selected = Some(BLACKWIRE);
        assert_eq!(
            choose(&[AIRPODS, BLACKWIRE], &i),
            Some((1, MicProfile::WiredUsbWideband))
        );
        assert_eq!(profile_of(REALTEK, &i), MicProfile::Generic);
        i.airpods_name = Some("Headset (AirPods Pro Hands-Free)");
        assert_eq!(
            profile_of("Headset (AirPods Pro Hands-Free)", &i),
            MicProfile::AirPodsHfp
        );
    }

    #[test]
    fn virtual_detection() {
        assert!(is_virtual(STEAM));
        assert!(is_virtual("CABLE Output (VB-Audio Virtual Cable)"));
        assert!(!is_virtual(AIRPODS));
        assert!(!is_virtual(BLACKWIRE));
    }
}
