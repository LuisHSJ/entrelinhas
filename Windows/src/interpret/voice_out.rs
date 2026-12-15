//! Where the room's voice goes: VB-Cable's "CABLE Input" (a speaker that comes out of
//! "CABLE Output", the mic meeting apps pick), or the default speakers for a preview. 16-bit
//! mono PCM at any rate; Windows converts it to the endpoint's format.

use std::collections::VecDeque;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use wasapi::{DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat};

use crate::audio::ComGuard;
use crate::audio::devices::{AudioInputDevice, enumerate_capture_devices, enumerate_render_devices};

pub const CABLE_INPUT: &str = "CABLE Input";
pub const CABLE_OUTPUT: &str = "CABLE Output";

fn is_cable(name: &str, which: &str) -> bool {
    name.to_lowercase().contains(&which.to_lowercase())
}

/// The virtual mic's speaker side, where the app plays the voice.
pub fn cable_input() -> Option<AudioInputDevice> {
    enumerate_render_devices().into_iter().find(|d| d.is_available && is_cable(&d.name, CABLE_INPUT))
}

/// Whether the cable's mic side exists (what meeting apps are pointed at).
pub fn cable_output_exists() -> bool {
    enumerate_capture_devices().into_iter().any(|d| is_cable(&d.name, CABLE_OUTPUT))
}

/// Whether Windows made the cable the default speaker (then the computer plays into it and the
/// user hears nothing).
pub fn cable_is_default_speaker() -> bool {
    enumerate_render_devices().into_iter().any(|d| d.is_default && is_cable(&d.name, CABLE_INPUT))
}

/// Plays what arrives on `audio` (mono samples at `rate`) on `device` (None: the default
/// speakers) until the channel closes, then lets the tail play out. Blocks.
pub fn play(device: Option<&str>, rate: u32, audio: mpsc::Receiver<Vec<i16>>) -> Result<()> {
    let _com = ComGuard::init_mta();
    let enumerator = DeviceEnumerator::new().map_err(|e| anyhow!("WASAPI: {e}"))?;
    let device = match device {
        Some(id) => enumerator.get_device(id),
        None => enumerator.get_default_device(Direction::Render),
    }
    .map_err(|e| anyhow!("Saída de áudio indisponível: {e}"))?;
    let mut client = device.get_iaudioclient().map_err(|e| anyhow!("WASAPI: {e}"))?;
    let format = WaveFormat::new(16, 16, SampleType::Int, rate as usize, 1, None);
    client
        .initialize_client(
            &format,
            Direction::Render,
            StreamMode::PollingShared { autoconvert: true, buffer_duration_hns: 2_000_000 },
            None,
        )
        .map_err(|e| anyhow!("WASAPI: {e}"))?;
    let render = client.get_audiorenderclient().map_err(|e| anyhow!("WASAPI: {e}"))?;
    let mut queue: VecDeque<u8> = VecDeque::new();
    let mut open = true;
    let mut started = false;
    loop {
        // Take what has arrived; wait a little when there is nothing to play.
        loop {
            let next = if queue.is_empty() && open {
                audio.recv_timeout(Duration::from_millis(20))
            } else {
                audio.try_recv().map_err(|e| match e {
                    mpsc::TryRecvError::Empty => mpsc::RecvTimeoutError::Timeout,
                    mpsc::TryRecvError::Disconnected => mpsc::RecvTimeoutError::Disconnected,
                })
            };
            match next {
                Ok(samples) => {
                    for s in samples {
                        queue.extend(s.to_le_bytes());
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    open = false;
                    break;
                }
            }
        }
        if !open && queue.is_empty() {
            break;
        }
        let space = client.get_available_space_in_frames().unwrap_or(0) as usize;
        let frames = space.min(queue.len() / 2);
        if frames > 0 {
            render
                .write_to_device_from_deque(frames, &mut queue, None)
                .map_err(|e| anyhow!("WASAPI: {e}"))?;
            if !started {
                client.start_stream().map_err(|e| anyhow!("WASAPI: {e}"))?;
                started = true;
            }
        } else if !queue.is_empty() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    if started {
        // The tail still in the device's buffer.
        let deadline = Instant::now() + Duration::from_secs(1);
        while client.get_current_padding().unwrap_or(0) > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = client.stop_stream();
    }
    Ok(())
}

/// Linear resample of mono PCM (Windows' voice gives 16–22 kHz; fine for speech).
pub fn resample(samples: &[i16], from: u32, to: u32) -> Vec<i16> {
    if from == to || samples.is_empty() {
        return samples.to_vec();
    }
    let n = (samples.len() as u64 * to as u64 / from as u64) as usize;
    (0..n)
        .map(|i| {
            let pos = i as f64 * from as f64 / to as f64;
            let j = pos.floor() as usize;
            let frac = pos - j as f64;
            let a = samples[j.min(samples.len() - 1)] as f64;
            let b = samples[(j + 1).min(samples.len() - 1)] as f64;
            (a + (b - a) * frac) as i16
        })
        .collect()
}
