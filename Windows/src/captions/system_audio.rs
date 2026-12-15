//! What the computer is playing (WASAPI loopback on the default output), as 16 kHz mono
//! samples in ~100 ms chunks, for the live subtitles. Its own stream, separate from the
//! meeting recorder's, so subtitles work with or without a recording.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use tracing::debug;
use wasapi::{DeviceEnumerator, Direction, StreamMode};

use crate::audio::ComGuard;
use crate::audio::capture::{StreamingResampler, TARGET_SAMPLE_RATE, decode_wasapi_bytes_to_mono_f32, wave_format_sample_type};

/// Samples per chunk handed on (100 ms).
const CHUNK: usize = TARGET_SAMPLE_RATE as usize / 10;

pub struct SystemAudio {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl SystemAudio {
    /// Starts capturing; `on_chunk` gets each chunk on the capture thread and returns false to
    /// stop. Silence is sent as zeros while nothing plays, so the listener's clock keeps time
    /// (and can tell when someone stopped talking). Returns the output device's name.
    pub fn start(mut on_chunk: impl FnMut(Vec<i16>) -> bool + Send + 'static) -> Result<(Self, String)> {
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<String>>();
        let stop_bg = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("entrelinhas-captions-audio".into())
            .spawn(move || {
                let _com = ComGuard::init_mta();
                if let Err(e) = run(&stop_bg, &ready_tx, &mut on_chunk) {
                    debug!(error = %e, "captions: system audio ended");
                    let _ = ready_tx.send(Err(e));
                }
            })
            .context("Não foi possível iniciar a captura do áudio do sistema")?;
        let name = ready_rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| anyhow!("A captura do áudio do sistema demorou demais para iniciar"))??;
        Ok((Self { stop, worker: Some(worker) }, name))
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

impl Drop for SystemAudio {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    stop: &AtomicBool,
    ready: &std::sync::mpsc::Sender<Result<String>>,
    on_chunk: &mut impl FnMut(Vec<i16>) -> bool,
) -> Result<()> {
    let enumerator = DeviceEnumerator::new().map_err(|e| anyhow!("Não foi possível listar os dispositivos de áudio: {e}"))?;
    let device = enumerator
        .get_default_device(Direction::Render)
        .map_err(|e| anyhow!("Nenhuma saída de áudio padrão: {e}"))?;
    let name = device.get_friendlyname().unwrap_or_else(|_| "Áudio do sistema".to_string());
    let mut client = device
        .get_iaudioclient()
        .map_err(|e| anyhow!("Não foi possível ativar a captura do áudio do sistema: {e}"))?;
    let format = client
        .get_mixformat()
        .map_err(|e| anyhow!("Não foi possível ler o formato do áudio do sistema: {e}"))?;
    let (period, _) = client.get_device_period().unwrap_or((100_000, 30_000));
    // Capture on a render device turns on AUDCLNT_STREAMFLAGS_LOOPBACK in wasapi 0.28.
    client
        .initialize_client(
            &format,
            Direction::Capture,
            StreamMode::PollingShared { autoconvert: false, buffer_duration_hns: period.max(200_000) },
            None,
        )
        .map_err(|e| anyhow!("Não foi possível iniciar a captura do áudio do sistema: {e}"))?;
    let capture = client
        .get_audiocaptureclient()
        .map_err(|e| anyhow!("Não foi possível acessar a captura do áudio do sistema: {e}"))?;
    client
        .start_stream()
        .map_err(|e| anyhow!("Não foi possível começar a captura do áudio do sistema: {e}"))?;
    let _ = ready.send(Ok(name));

    let channels = format.get_nchannels().max(1) as usize;
    let bits = format.get_bitspersample();
    let valid_bits = format.get_validbitspersample();
    let sample_type = wave_format_sample_type(&format);
    let mut resampler = StreamingResampler::new(format.get_samplespersec(), TARGET_SAMPLE_RATE);
    let mut raw = VecDeque::with_capacity(32_768);
    let mut resampled = Vec::with_capacity(4096);
    let mut pending: Vec<i16> = Vec::with_capacity(CHUNK * 2);
    let mut last_tick = Instant::now();

    let result = loop {
        if stop.load(Ordering::SeqCst) {
            break Ok(());
        }
        thread::sleep(Duration::from_millis(10));
        let dt = last_tick.elapsed();
        last_tick = Instant::now();

        let mut received = false;
        loop {
            let frames = match capture.get_next_packet_size() {
                Ok(Some(n)) => n,
                Ok(None) => 0,
                Err(e) => {
                    let _ = client.stop_stream();
                    return Err(anyhow!("A captura do áudio do sistema foi interrompida: {e}"));
                }
            };
            if frames == 0 {
                break;
            }
            raw.clear();
            capture
                .read_from_device_to_deque(&mut raw)
                .map_err(|e| anyhow!("Falha ao ler o áudio do sistema: {e}"))?;
            received = true;
            let mono = decode_wasapi_bytes_to_mono_f32(raw.make_contiguous(), channels, bits, valid_bits, sample_type);
            resampled.clear();
            resampler.process_into(&mono, &mut resampled);
            pending.extend(resampled.iter().map(|&s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16));
        }
        // Loopback delivers no packets while nothing plays: fill the gap with silence.
        if !received {
            let silent = ((dt.as_secs_f64() * TARGET_SAMPLE_RATE as f64).round() as usize).min(TARGET_SAMPLE_RATE as usize / 2);
            pending.extend(std::iter::repeat_n(0i16, silent));
        }
        let mut keep_going = true;
        while pending.len() >= CHUNK && keep_going {
            let rest = pending.split_off(CHUNK);
            keep_going = on_chunk(std::mem::replace(&mut pending, rest));
        }
        if !keep_going {
            break Ok(());
        }
    };
    let _ = client.stop_stream();
    result
}
