//! Pure endpoint matching and Bluetooth classification logic (unit-tested, no COM).

use slopflow_core::EndpointIdentity;

/// Index of the candidate that is "the same" endpoint as `target`:
/// 1. identical `endpoint_id`;
/// 2. same `container_id` (same physical device) with the same hands-free-ness, which
///    re-finds an HFP endpoint re-created after the headset was re-paired or put back in its
///    case;
/// 3. identical friendly name.
pub fn find_in(target: &EndpointIdentity, candidates: &[EndpointIdentity]) -> Option<usize> {
    if let Some(i) = candidates
        .iter()
        .position(|c| !target.endpoint_id.is_empty() && c.endpoint_id == target.endpoint_id)
    {
        return Some(i);
    }
    if let Some(cid) = target.container_id.as_deref() {
        if let Some(i) = candidates.iter().position(|c| {
            c.container_id
                .as_deref()
                .is_some_and(|x| x.eq_ignore_ascii_case(cid))
                && c.is_hands_free == target.is_hands_free
        }) {
            return Some(i);
        }
    }
    if !target.friendly_name.is_empty() {
        return candidates
            .iter()
            .position(|c| c.friendly_name == target.friendly_name);
    }
    None
}

/// `(is_bluetooth, is_hands_free)` for an endpoint.
///
/// `adapter_id` is the device id of the audio adapter the endpoint is wired to (from the
/// device topology). When it is known it is authoritative (`BTHENUM` / `BTHHFENUM`); name
/// heuristics are only used when it is unavailable.
pub fn classify(adapter_id: Option<&str>, friendly_name: &str) -> (bool, bool) {
    let name = friendly_name.to_ascii_lowercase();
    let name_hf = name.contains("hands-free") || name.contains("hands free");
    match adapter_id {
        Some(id) => {
            let id = id.to_ascii_lowercase();
            let hf_bus = id.contains("bthhfenum");
            let bt = hf_bus || id.contains("bthenum");
            (bt, bt && (hf_bus || name_hf))
        }
        None => {
            let bt = name.contains("airpods")
                || name.contains("bluetooth")
                || name.contains("bt ")
                || name_hf;
            (bt, bt && (name_hf || name.contains("headset")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(id: &str, name: &str, cid: Option<&str>, hf: bool) -> EndpointIdentity {
        EndpointIdentity {
            endpoint_id: id.into(),
            friendly_name: name.into(),
            container_id: cid.map(String::from),
            is_bluetooth: hf,
            is_hands_free: hf,
            native_sample_rate: None,
        }
    }

    #[test]
    fn exact_id_wins() {
        let t = ep("a", "Mic", Some("{1}"), false);
        let c = vec![
            ep("b", "Mic", Some("{1}"), false),
            ep("a", "Other", None, false),
        ];
        assert_eq!(find_in(&t, &c), Some(1));
    }

    #[test]
    fn container_match_when_id_changed() {
        let t = ep("old", "Headset (AirPods Pro)", Some("{AB}"), true);
        let c = vec![
            ep("x", "Speakers", Some("{AB}"), false),
            ep("new", "Headset (AirPods Pro)", Some("{ab}"), true),
        ];
        assert_eq!(find_in(&t, &c), Some(1));
    }

    #[test]
    fn container_match_requires_same_hands_free() {
        let t = ep("old", "Pods HF", Some("{AB}"), true);
        let c = vec![ep("n", "Pods stereo", Some("{AB}"), false)];
        assert_eq!(find_in(&t, &c), None);
    }

    #[test]
    fn falls_back_to_name() {
        let t = ep("old", "Blackwire 3220", None, false);
        let c = vec![ep("n", "Blackwire 3220", None, false)];
        assert_eq!(find_in(&t, &c), Some(0));
    }

    #[test]
    fn no_match_and_empty() {
        let t = ep("old", "Mic", None, false);
        assert_eq!(find_in(&t, &[]), None);
        assert_eq!(find_in(&t, &[ep("n", "Other", None, false)]), None);
        assert_eq!(
            find_in(&EndpointIdentity::default(), &[EndpointIdentity::default()]),
            None
        );
    }

    #[test]
    fn classify_by_adapter_id() {
        assert_eq!(
            classify(Some(r"{2}.\\?\bthhfenum#{abc}"), "Headset"),
            (true, true)
        );
        assert_eq!(
            classify(Some(r"BTHENUM\DEV_1"), "Headphones"),
            (true, false)
        );
        assert_eq!(
            classify(Some(r"USB\VID_047F"), "Blackwire 3220 Hands-Free"),
            (false, false)
        );
    }

    #[test]
    fn classify_name_fallback() {
        assert_eq!(
            classify(None, "Headset Microphone (AirPods Pro Hands-Free AG Audio)"),
            (true, true)
        );
        assert_eq!(
            classify(None, "Microphone (Blackwire 3220 Series)"),
            (false, false)
        );
    }
}
