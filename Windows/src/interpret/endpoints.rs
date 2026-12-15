//! Windows' default speaker and mic. A freshly installed VB-Cable can take them: then everything
//! the computer plays goes into the cable and the user hears nothing (a user of the old app took
//! that for Entrelinhas breaking their sound). The defaults are set through `IPolicyConfig`, the
//! interface Windows' own Sound settings use; it is undocumented but stable since Windows 7.
//!
//! Adapted from Cicada (https://github.com/wquguru/cicada, Apache-2.0): rewritten from C# to Rust
//! and changed. See NOTICE and Vendor/LICENSE-cicada.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Mutex;

use anyhow::{Result, anyhow};
use windows::Win32::Media::Audio::{
    EDataFlow, ERole, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eCommunications, eConsole,
    eMultimedia, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR};

use crate::audio::ComGuard;
use crate::audio::devices::{enumerate_capture_devices, enumerate_render_devices};

const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
/// `IPolicyConfig::SetDefaultEndpoint`: after IUnknown's 3 and the 10 methods before it.
const SET_DEFAULT_ENDPOINT_SLOT: usize = 13;

/// The last real default speaker seen, for giving the sound back to it rather than to whichever
/// output comes first (often a monitor's HDMI).
static LAST_SPEAKER: Mutex<Option<String>> = Mutex::new(None);

const ROLES: [ERole; 3] = [eConsole, eMultimedia, eCommunications];

/// "<flow>/<role>" (render 0, capture 1; console 0, multimedia 1, communications 2).
fn key(flow: EDataFlow, role: ERole) -> String {
    format!("{}/{}", flow.0, role.0)
}

/// Every default endpoint now, by "<flow>/<role>".
pub fn defaults() -> BTreeMap<String, String> {
    let _com = ComGuard::init_mta();
    let mut out = BTreeMap::new();
    let Ok(enumerator) = (unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) }) else {
        return out;
    };
    for flow in [eRender, eCapture] {
        for role in ROLES {
            let id = unsafe { enumerator.GetDefaultAudioEndpoint(flow, role) }
                .and_then(|d| unsafe { d.GetId() })
                .ok()
                .and_then(|p| unsafe { p.to_string() }.ok());
            if let Some(id) = id {
                out.insert(key(flow, role), id);
            }
        }
    }
    out
}

/// The ids of the cable's endpoints (both sides).
pub fn cable_ids() -> Vec<String> {
    enumerate_render_devices()
        .into_iter()
        .chain(enumerate_capture_devices())
        .filter(|d| d.name.to_lowercase().contains("cable"))
        .map(|d| d.id)
        .collect()
}

/// Remembers the default speaker, unless it is the cable.
pub fn remember_speaker(defaults: &BTreeMap<String, String>) {
    let Some(id) = defaults.get(&key(eRender, eConsole)) else { return };
    if cable_ids().iter().any(|c| c == id) {
        return;
    }
    if let Ok(mut last) = LAST_SPEAKER.lock() {
        *last = Some(id.clone());
    }
}

/// The defaults to set back after the install: each one the cable took from a real device.
pub fn to_restore(
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
    is_cable: impl Fn(&str) -> bool,
) -> Vec<(String, String)> {
    after
        .iter()
        .filter(|(k, now)| is_cable(now) && before.get(*k).is_some_and(|b| !is_cable(b)))
        .map(|(k, _)| (k.clone(), before[k].clone()))
        .collect()
}

/// Makes `id` the default for `role` ("<flow>/<role>" keys carry it).
pub fn set_default(id: &str, role: i32) -> Result<()> {
    let _com = ComGuard::init_mta();
    unsafe {
        let unknown: IUnknown = CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL)?;
        let mut raw: *mut c_void = std::ptr::null_mut();
        unknown.query(&IID_POLICY_CONFIG, &mut raw).ok()?;
        if raw.is_null() {
            return Err(anyhow!("IPolicyConfig indisponível"));
        }
        let vtable = *(raw as *const *const usize);
        type SetDefault = unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT;
        let set: SetDefault = std::mem::transmute(*vtable.add(SET_DEFAULT_ENDPOINT_SLOT));
        let wide = HSTRING::from(id);
        let hr = set(raw, PCWSTR(wide.as_ptr()), ERole(role));
        // Release the reference `query` added.
        let _ = IUnknown::from_raw(raw);
        hr.ok()?;
    }
    Ok(())
}

/// Gives back every default the cable took since `before`. Returns how many.
pub fn give_back(before: &BTreeMap<String, String>) -> usize {
    let cables = cable_ids();
    let mut n = 0;
    for (k, id) in to_restore(before, &defaults(), |x| cables.iter().any(|c| c == x)) {
        let role = k.split('/').nth(1).and_then(|r| r.parse().ok()).unwrap_or(0);
        match set_default(&id, role) {
            Ok(()) => {
                tracing::info!(key = %k, "cable: default given back");
                n += 1;
            }
            Err(e) => tracing::warn!(key = %k, error = %e, "cable: couldn't give the default back"),
        }
    }
    n
}

/// The speaker comes back from the cable: the last real one seen (else the first) becomes the
/// default for every role.
pub fn restore_speaker() -> Result<()> {
    let last = LAST_SPEAKER.lock().ok().and_then(|l| l.clone());
    let real: Vec<_> = enumerate_render_devices()
        .into_iter()
        .filter(|d| d.is_available && !d.name.to_lowercase().contains("cable"))
        .collect();
    let speaker = real
        .iter()
        .find(|d| Some(&d.id) == last.as_ref())
        .or_else(|| real.first())
        .ok_or_else(|| anyhow!("Não encontrei fones nem alto-falantes."))?;
    for role in ROLES {
        set_default(&speaker.id, role.0)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_cable_took_is_given_back() {
        let before: BTreeMap<String, String> =
            [("0/0", "spk"), ("0/1", "spk"), ("0/2", "cable-in"), ("1/0", "mic")]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
        let after: BTreeMap<String, String> =
            [("0/0", "cable-in"), ("0/1", "spk"), ("0/2", "cable-in"), ("1/0", "cable-out")]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
        let back = to_restore(&before, &after, |x| x.starts_with("cable"));
        assert_eq!(back, vec![("0/0".to_string(), "spk".to_string()), ("1/0".to_string(), "mic".to_string())]);
    }

    /// The real call, changing nothing: each default set again to itself.
    #[test]
    #[ignore]
    fn setting_the_current_defaults_again_works() {
        let before = defaults();
        assert!(before.contains_key("0/0"), "{before:?}");
        for (k, id) in &before {
            let role = k.split('/').nth(1).unwrap().parse().unwrap();
            set_default(id, role).unwrap();
        }
        assert_eq!(defaults(), before);
        assert_eq!(give_back(&before), 0);
    }
}
