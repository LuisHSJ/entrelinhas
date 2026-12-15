//! The echo check. On speakers the mic hears the meeting too: a press made while the other side was
//! talking would send their own words back to them (measured on the old app). While the key is held
//! the computer's sound is watched through a loopback of the default speaker; if it played through
//! most of the press, nothing is said. With headphones or a headset the mic can't hear the meeting,
//! so there is nothing to watch.
//!
//! Adapted from Cicada (https://github.com/wquguru/cicada, Apache-2.0): rewritten from C# to Rust
//! and changed. See NOTICE and Vendor/LICENSE-cicada.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tracing::{debug, warn};
use wasapi::{DeviceEnumerator, Direction, StreamMode};
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::{GUID, HRESULT, IUnknown, Interface};

use crate::audio::ComGuard;
use crate::audio::capture::{compute_rms_and_db, decode_wasapi_bytes_to_mono_f32, wave_format_sample_type};

/// Loud: the old app's gate, about -40 dBFS.
pub const LOUD: f32 = 0.01;
/// Share of the press the computer may play through before it counts as echo (the old app's).
pub const ECHO_SHARE: f32 = 0.5;

/// Where the computer's sound goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Something the mic can hear.
    Speakers,
    /// Headphones or a headset: the mic can't hear the meeting.
    Headphones,
    /// The virtual cable: the user's sound was taken (nothing reaches the room's mic either).
    Cable,
}

/// What the computer played while the key was held.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Played {
    pub output: Output,
    pub loud: Duration,
    pub total: Duration,
}

impl Played {
    pub fn share(&self) -> f32 {
        if self.total.is_zero() { 0.0 } else { (self.loud.as_secs_f64() / self.total.as_secs_f64()) as f32 }
    }

    /// Whether the press is dropped as the meeting's echo.
    pub fn is_echo(&self) -> bool {
        self.output == Output::Speakers && self.share() > ECHO_SHARE
    }

    pub fn summary(&self) -> String {
        format!("{:?}, played {:.0}% of {} ms", self.output, self.share() * 100.0, self.total.as_millis())
    }
}

/// Watches the computer's sound from now until `finish`.
pub struct Watch {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<Option<Played>>>,
}

pub fn watch() -> Watch {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let thread = thread::Builder::new()
        .name("interpret-echo".into())
        .spawn(move || match run(&flag) {
            Ok(p) => Some(p),
            Err(e) => {
                warn!(error = %e, "interpret: couldn't watch the computer's sound");
                None
            }
        })
        .ok();
    Watch { stop, thread }
}

impl Watch {
    /// What was played; None when it couldn't be watched (then the press goes, as before).
    pub fn finish(mut self) -> Option<Played> {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.take().and_then(|t| t.join().ok()).flatten()
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn run(stop: &AtomicBool) -> anyhow::Result<Played> {
    let _com = ComGuard::init_mta();
    let device = DeviceEnumerator::new()?.get_default_device(Direction::Render)?;
    let name = device.get_friendlyname().unwrap_or_default();
    let output = if name.to_lowercase().contains("cable") {
        Output::Cable
    } else if headphones_now() {
        Output::Headphones
    } else {
        Output::Speakers
    };
    let mut played = Played { output, loud: Duration::ZERO, total: Duration::ZERO };
    if output != Output::Speakers {
        debug!(device = %name, ?output, "interpret: no echo to watch");
        return Ok(played);
    }

    let mut client = device.get_iaudioclient()?;
    let format = client.get_mixformat()?;
    let (period, _) = client.get_device_period().unwrap_or((100_000, 30_000));
    // Passing Capture to a render device's client makes it a loopback (see audio/loopback.rs).
    client.initialize_client(
        &format,
        Direction::Capture,
        StreamMode::PollingShared { autoconvert: false, buffer_duration_hns: period.max(200_000) },
        None,
    )?;
    let capture = client.get_audiocaptureclient()?;
    client.start_stream()?;
    let channels = format.get_nchannels().max(1) as usize;
    let bits = format.get_bitspersample();
    let valid = format.get_validbitspersample();
    let kind = wave_format_sample_type(&format);

    let mut raw = VecDeque::with_capacity(32_768);
    let mut tick = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(20));
        let dt = tick.elapsed();
        tick = Instant::now();
        let mut mono = Vec::new();
        while let Ok(Some(frames)) = capture.get_next_packet_size() {
            if frames == 0 {
                break;
            }
            raw.clear();
            if capture.read_from_device_to_deque(&mut raw).is_err() {
                break;
            }
            mono.extend(decode_wasapi_bytes_to_mono_f32(raw.make_contiguous(), channels, bits, valid, kind));
        }
        // No packets: nothing is playing (loopback sends none in silence).
        played.total += dt;
        if !mono.is_empty() && compute_rms_and_db(&mono).0 >= LOUD {
            played.loud += dt;
        }
    }
    let _ = client.stop_stream();
    Ok(played)
}

/// PKEY_AudioEndpoint_FormFactor.
const FORM_FACTOR: (GUID, u32) = (GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), 0);
/// EndpointFormFactor: Headphones, Headset.
const HEADPHONES: u32 = 3;
const HEADSET: u32 = 5;
const VT_UI4: u16 = 19;

/// Whether the default speaker is headphones or a headset. Read through the property store's
/// vtable, as audio/cues.rs does, so the crate needs no PROPVARIANT feature.
fn headphones_now() -> bool {
    form_factor().is_some_and(|f| f == HEADPHONES || f == HEADSET)
}

fn form_factor() -> Option<u32> {
    #[repr(C)]
    struct PropertyKey {
        fmtid: GUID,
        pid: u32,
    }
    type OpenStore = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> HRESULT;
    type GetValue = unsafe extern "system" fn(*mut c_void, *const PropertyKey, *mut [u64; 3]) -> HRESULT;
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let raw = device.as_raw();
        let vtable = *(raw as *const *const *const c_void);
        // IMMDevice: IUnknown's 3, Activate, then OpenPropertyStore(STGM_READ).
        let open: OpenStore = std::mem::transmute(*vtable.add(4));
        let mut store: *mut c_void = std::ptr::null_mut();
        open(raw, 0, &mut store).ok().ok()?;
        if store.is_null() {
            return None;
        }
        let store = IUnknown::from_raw(store);
        let vtable = *(store.as_raw() as *const *const *const c_void);
        // IPropertyStore: IUnknown's 3, GetCount, GetAt, then GetValue.
        let get: GetValue = std::mem::transmute(*vtable.add(5));
        let key = PropertyKey { fmtid: FORM_FACTOR.0, pid: FORM_FACTOR.1 };
        let mut value = [0u64; 3];
        get(store.as_raw(), &key, &mut value).ok().ok()?;
        // PROPVARIANT: vt in the first 2 bytes, the value from byte 8.
        let vt = (value[0] & 0xffff) as u16;
        (vt == VT_UI4).then_some(value[1] as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn played(output: Output, loud_ms: u64, total_ms: u64) -> Played {
        Played { output, loud: Duration::from_millis(loud_ms), total: Duration::from_millis(total_ms) }
    }

    #[test]
    fn only_speakers_playing_through_most_of_the_press_is_echo() {
        assert!(played(Output::Speakers, 1600, 3000).is_echo());
        assert!(!played(Output::Speakers, 1500, 3000).is_echo());
        assert!(!played(Output::Speakers, 0, 3000).is_echo());
        assert!(!played(Output::Headphones, 3000, 3000).is_echo());
        assert!(!played(Output::Cable, 3000, 3000).is_echo());
        assert!(!played(Output::Speakers, 0, 0).is_echo());
    }

    /// The real speaker: what it is and what it played over a second.
    #[test]
    #[ignore]
    fn the_speaker_can_be_watched() {
        let w = watch();
        std::thread::sleep(Duration::from_secs(1));
        let p = w.finish().expect("watched");
        let _com = ComGuard::init_mta();
        let name = DeviceEnumerator::new().and_then(|e| e.get_default_device(Direction::Render)).and_then(|d| d.get_friendlyname());
        eprintln!("{} (default speaker {name:?}, form factor {:?})", p.summary(), form_factor());
        if p.output == Output::Speakers {
            // Opening the loopback takes a moment of the press.
            assert!(p.total >= Duration::from_millis(500), "{p:?}");
        }
    }

    /// A tone on the speaker through most of a press counts as echo (the loopback hears it after
    /// Windows' volume, as the mic would).
    #[test]
    #[ignore]
    fn a_tone_on_the_speaker_is_echo() {
        let w = watch();
        std::thread::sleep(Duration::from_millis(400));
        let (tx, rx) = std::sync::mpsc::channel();
        let rate = 24_000;
        let tone: Vec<i16> = (0..rate * 3 / 2)
            .map(|i| ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.08 * 32767.0) as i16)
            .collect();
        tx.send(tone).unwrap();
        drop(tx);
        crate::interpret::voice_out::play(None, rate as u32, rx).unwrap();
        let p = w.finish().expect("watched");
        eprintln!("{}", p.summary());
        assert_eq!(p.output, Output::Speakers);
        assert!(p.is_echo(), "{p:?}");
    }
}
