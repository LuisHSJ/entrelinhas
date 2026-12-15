//! The local voice: Kyutai's Pocket TTS (100M parameters, runs faster than real time on the
//! CPU), used when ElevenLabs can't speak. It replaced the Windows voice there: in the test of
//! 8/12/2026 it sounded natural in Portuguese, Spanish and English and Cohere transcribed every
//! sentence back word for word, its first audio in about 0.1 s.
//!
//! The ONNX export (KevinAHM's, one folder per language under `models/voice`) has four models:
//! `text_conditioner` turns the SentencePiece ids into embeddings; `flow_lm_main`, a transformer
//! with a KV cache, first reads the voice (a state saved from a reference recording) and the text,
//! then gives a conditioning per audio frame and whether speech has ended; `flow_lm_flow` turns
//! that conditioning plus noise into the frame's latent (one step of the flow); `mimi_decoder`, a
//! streaming codec, turns each latent into 80 ms of 24 kHz audio. This file is our own port of the
//! pipeline in Kyutai's `pocket-tts` (text preparation, end-of-speech rule, chunking) onto the app's
//! ONNX Runtime. Not thread-safe: one sentence at a time.
//!
//! A voice is a state saved from the model it was made with, so it must come from the same
//! checkpoint as the export. Kyutai replaced the Portuguese and Spanish models on 24/9/2026 and the
//! export is from before that (its tokenizers are the ones of commit 5a2c0b777d of
//! kyutai/pocket-tts-without-voice-cloning): Rafael and Lola come from that commit. With today's
//! voices the model mumbled a syllable and stopped. English (`english_2026-04`) never changed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result, anyhow, bail};
use parakeet_rs::ort;
use ort::session::{Session, SessionInputValue};
use ort::value::{DynValue, Tensor};
use serde_json::Value;
use tracing::info;

use crate::captions::spm::SentencePiece;

pub const RATE: u32 = 24_000;
/// The spread of the noise each frame starts from (its variance). Lower is flatter and safer.
const TEMPERATURE: f32 = 0.7;
/// Speech has ended once the end logit passes this.
const EOS_THRESHOLD: f32 = -4.0;
/// Frames before an end is believed (a short sentence can look finished at its start).
const MIN_FRAMES_BEFORE_EOS: usize = 6;
/// Flow steps per frame (the export was trained for one).
const FLOW_STEPS: usize = 1;
/// The model is trained on single sentences: longer text goes in chunks of up to this many ids.
const MAX_TOKENS_PER_CHUNK: usize = 50;
/// A fresh decoder starts with a small step, heard as a click: the first 5 ms fade in.
const FADE_IN: usize = RATE as usize / 200;

/// The bundle folder and voice each language uses.
fn voice_for(lang: &str) -> Option<(&'static str, &'static str)> {
    match super::press::key(lang) {
        "pt" => Some(("portuguese", "rafael")),
        "es" => Some(("spanish", "lola")),
        "en" => Some(("english_2026-04", "alba")),
        _ => None,
    }
}

pub fn root(models_dir: &Path) -> PathBuf {
    models_dir.join("voice")
}

fn paths(models_dir: &Path, lang: &str) -> Option<(PathBuf, PathBuf)> {
    let (bundle, voice) = voice_for(lang)?;
    let folder = root(models_dir).join(bundle);
    let voice = folder.join("voices").join(format!("{voice}.safetensors"));
    Some((folder, voice))
}

/// Whether the local voice can speak `lang` (its files are here).
pub fn has(models_dir: &Path, lang: &str) -> bool {
    paths(models_dir, lang).is_some_and(|(folder, voice)| {
        voice.is_file()
            && ["bundle.json", "tokenizer.model", "text_conditioner.onnx", "flow_lm_main_int8.onnx", "flow_lm_flow_int8.onnx", "mimi_decoder_int8.onnx"]
                .iter()
                .all(|f| folder.join(f).is_file())
    })
}

/// The voice last used, kept loaded (about 0.3 GB) so the next sentence starts at once.
static LOADED: Mutex<Option<(PathBuf, Pocket)>> = Mutex::new(None);

/// `text` spoken in `lang`, handed to `out` as it is made (16-bit mono at `RATE`). Blocks; returns
/// how many samples were made.
pub fn speak(models_dir: &Path, lang: &str, text: &str, mut out: impl FnMut(Vec<i16>)) -> Result<usize> {
    let mut loaded = LOADED.lock().map_err(|_| anyhow!("voz local travada"))?;
    let pocket = ensure(&mut loaded, models_dir, lang)?;
    pocket.speak(text, |pcm| {
        out(pcm.iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16).collect());
        true
    })
}

/// Loads the voice for `lang` ahead of the sentence (when it is here and not loaded yet).
pub fn warm(models_dir: &Path, lang: &str) {
    if !has(models_dir, lang) {
        return;
    }
    if let Ok(mut loaded) = LOADED.lock() {
        if let Err(e) = ensure(&mut loaded, models_dir, lang) {
            tracing::warn!(error = %e, "pocket: could not load the voice");
        }
    }
}

fn ensure<'a>(loaded: &'a mut Option<(PathBuf, Pocket)>, models_dir: &Path, lang: &str) -> Result<&'a mut Pocket> {
    let (folder, voice) = paths(models_dir, lang).ok_or_else(|| anyhow!("A voz local não fala {lang}"))?;
    if loaded.as_ref().is_none_or(|(v, _)| *v != voice) {
        *loaded = None;
        let started = std::time::Instant::now();
        let pocket = Pocket::load(&folder, &voice)?;
        info!(lang, ms = started.elapsed().as_millis() as u64, "pocket: voice loaded");
        *loaded = Some((voice, pocket));
    }
    Ok(&mut loaded.as_mut().expect("loaded above").1)
}

/// One state tensor the model hands back each step: fed as `input`, returned as `output`.
struct Slot {
    input: String,
    output: String,
}

pub struct Pocket {
    text: Session,
    main: Session,
    flow: Session,
    mimi: Session,
    spm: SentencePiece,
    flow_slots: Vec<Slot>,
    /// The transformer's state with the voice read: where every sentence starts.
    voice: Vec<DynValue>,
    mimi_slots: Vec<Slot>,
    mimi_start: Vec<DynValue>,
    latent_dim: usize,
    conditioning_dim: usize,
    frame_rate: f64,
    replace: &'static [(char, &'static str)],
    rng: Rng,
}

fn session(path: &Path, threads: usize) -> Result<Session> {
    let env = crate::models::stt::shared_ort_environment()?;
    let err = |e: ort::Error<ort::session::builder::SessionBuilder>| anyhow!("{e}");
    let builder = Session::builder(&env).map_err(|e| anyhow!("{e}"))?;
    let builder = builder.with_intra_threads(threads).map_err(err)?;
    let builder = builder.with_inter_threads(1).map_err(err)?;
    let mut builder = builder.with_intra_op_spinning(false).map_err(err)?;
    builder
        .commit_from_file(path)
        .map_err(|e| anyhow!("{}: {e}", path.display()))
}

/// What a manifest entry says a state tensor is.
struct Spec {
    module: String,
    key: String,
    dtype: String,
    fill: String,
    shape: Vec<usize>,
    slot: Slot,
}

fn specs(bundle: &Value, name: &str) -> Result<Vec<Spec>> {
    let list = bundle.get(name).and_then(Value::as_array).ok_or_else(|| anyhow!("bundle.json sem {name}"))?;
    let mut out = vec![];
    for m in list {
        let s = |k: &str| m.get(k).and_then(Value::as_str).map(str::to_string).ok_or_else(|| anyhow!("{name}: sem {k}"));
        let shape = m
            .get("shape")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow!("{name}: sem shape"))?
            .iter()
            .map(|d| d.as_u64().map(|d| d as usize).ok_or_else(|| anyhow!("{name}: shape inválido")))
            .collect::<Result<Vec<_>>>()?;
        out.push(Spec {
            module: s("module")?,
            key: s("key")?,
            dtype: s("dtype")?,
            fill: s("fill")?,
            shape,
            slot: Slot { input: s("input_name")?, output: s("output_name")? },
        });
    }
    Ok(out)
}

/// A tensor's data before it becomes an ONNX value.
enum Data {
    F32(Vec<f32>),
    I64(Vec<i64>),
    Bool(Vec<bool>),
}

impl Data {
    fn filled(dtype: &str, fill: &str, count: usize) -> Result<Self> {
        Ok(match dtype {
            "float32" => Data::F32(vec![
                match fill {
                    "nan" => f32::NAN,
                    "ones" => 1.0,
                    _ => 0.0,
                };
                count
            ]),
            "int64" => Data::I64(vec![if fill == "ones" { 1 } else { 0 }; count]),
            "bool" => Data::Bool(vec![fill == "ones"; count]),
            other => bail!("tipo de estado desconhecido: {other}"),
        })
    }

    fn value(self, shape: Vec<usize>) -> Result<DynValue> {
        Ok(match self {
            Data::F32(v) => Tensor::from_array((shape, v))?.into_dyn(),
            Data::I64(v) => Tensor::from_array((shape, v))?.into_dyn(),
            Data::Bool(v) => Tensor::from_array((shape, v))?.into_dyn(),
        })
    }
}

/// One tensor of a `.safetensors` file.
struct Saved<'a> {
    dtype: String,
    shape: Vec<usize>,
    bytes: &'a [u8],
}

impl Saved<'_> {
    fn f32s(&self) -> Result<Vec<f32>> {
        match self.dtype.as_str() {
            "F32" => Ok(self.bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap_or([0; 4]))).collect()),
            other => bail!("voz: tensor {other} onde se esperava F32"),
        }
    }

    fn first_i64(&self) -> Option<i64> {
        match self.dtype.as_str() {
            "I64" => self.bytes.get(..8).map(|b| i64::from_le_bytes(b.try_into().unwrap_or([0; 8]))),
            "I32" => self.bytes.get(..4).map(|b| i32::from_le_bytes(b.try_into().unwrap_or([0; 4])) as i64),
            _ => None,
        }
    }
}

fn read_safetensors(bytes: &[u8]) -> Result<HashMap<String, Saved<'_>>> {
    let n = u64::from_le_bytes(bytes.get(..8).ok_or_else(|| anyhow!("voz truncada"))?.try_into()?) as usize;
    let header: Value = serde_json::from_slice(bytes.get(8..8 + n).ok_or_else(|| anyhow!("voz truncada"))?)?;
    let data = &bytes[8 + n..];
    let mut out = HashMap::new();
    for (name, t) in header.as_object().ok_or_else(|| anyhow!("voz: cabeçalho inválido"))? {
        if name == "__metadata__" {
            continue;
        }
        let dtype = t.get("dtype").and_then(Value::as_str).unwrap_or("").to_string();
        let shape: Vec<usize> = t
            .get("shape")
            .and_then(Value::as_array)
            .map(|s| s.iter().filter_map(Value::as_u64).map(|d| d as usize).collect())
            .unwrap_or_default();
        let range = t.get("data_offsets").and_then(Value::as_array).ok_or_else(|| anyhow!("voz: {name} sem offsets"))?;
        let (a, b) = (
            range.first().and_then(Value::as_u64).unwrap_or(0) as usize,
            range.get(1).and_then(Value::as_u64).unwrap_or(0) as usize,
        );
        let bytes = data.get(a..b).ok_or_else(|| anyhow!("voz: {name} fora do arquivo"))?;
        out.insert(name.clone(), Saved { dtype, shape, bytes });
    }
    Ok(out)
}

/// The part of `src` that fits copied into the same place of `dst` (the voice's cache holds the
/// positions it read; the model's has room for a thousand).
fn copy_overlap<T: Copy>(src: &[T], src_shape: &[usize], dst: &mut [T], dst_shape: &[usize]) {
    let n = src_shape.len();
    if n == 0 || n != dst_shape.len() {
        return;
    }
    let overlap: Vec<usize> = src_shape.iter().zip(dst_shape).map(|(a, b)| *a.min(b)).collect();
    if overlap.contains(&0) {
        return;
    }
    let strides = |s: &[usize]| {
        let mut st = vec![1usize; s.len()];
        for i in (0..s.len() - 1).rev() {
            st[i] = st[i + 1] * s[i + 1];
        }
        st
    };
    let (ss, ds) = (strides(src_shape), strides(dst_shape));
    let row = overlap[n - 1];
    let mut at = vec![0usize; n - 1];
    loop {
        let s: usize = at.iter().zip(&ss).map(|(i, s)| i * s).sum();
        let d: usize = at.iter().zip(&ds).map(|(i, s)| i * s).sum();
        dst[d..d + row].copy_from_slice(&src[s..s + row]);
        let mut k = n - 1;
        loop {
            if k == 0 {
                return;
            }
            k -= 1;
            at[k] += 1;
            if at[k] < overlap[k] {
                break;
            }
            at[k] = 0;
        }
    }
}

/// The transformer's starting state: the manifest's empty state with the voice's tensors put in.
/// The voice has the cache (as many positions as the recording it came from) and how far it got
/// (`offset`); the export counts that in `step`.
fn voice_state(specs: &[Spec], voice: &HashMap<String, Saved>) -> Result<Vec<DynValue>> {
    let mut out = vec![];
    for spec in specs {
        let count: usize = spec.shape.iter().product();
        let get = |k: &str| voice.get(&format!("{}/{k}", spec.module));
        let data = if spec.key == "step" {
            let step = get("step")
                .and_then(|t| t.first_i64())
                .or_else(|| get("offset").and_then(|t| t.first_i64()))
                .or_else(|| get("current_end").and_then(|t| t.shape.first().map(|&d| d as i64)))
                .ok_or_else(|| anyhow!("voz sem posição para {}", spec.module))?;
            Data::I64(vec![step; count.max(1)])
        } else if let (Some(saved), "float32") = (get(&spec.key), spec.dtype.as_str()) {
            let values = saved.f32s()?;
            if saved.shape == spec.shape || values.len() == count {
                Data::F32(values)
            } else {
                let Data::F32(mut filled) = Data::filled(&spec.dtype, &spec.fill, count)? else { unreachable!() };
                copy_overlap(&values, &saved.shape, &mut filled, &spec.shape);
                Data::F32(filled)
            }
        } else {
            Data::filled(&spec.dtype, &spec.fill, count)?
        };
        out.push(data.value(spec.shape.clone())?);
    }
    Ok(out)
}

impl Pocket {
    pub fn load(folder: &Path, voice: &Path) -> Result<Self> {
        let bundle: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("bundle.json")).context("bundle.json")?)?;
        let num = |k: &str| bundle.get(k).and_then(Value::as_f64).ok_or_else(|| anyhow!("bundle.json sem {k}"));
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(4);
        let tokenizer = bundle.get("tokenizer_file").and_then(Value::as_str).unwrap_or("tokenizer.model");
        let flow_specs = specs(&bundle, "flow_lm_state_manifest")?;
        let mimi_specs = specs(&bundle, "mimi_state_manifest")?;
        let voice_bytes = std::fs::read(voice).with_context(|| format!("ler {}", voice.display()))?;
        let saved = read_safetensors(&voice_bytes)?;
        let voice_values = voice_state(&flow_specs, &saved)?;
        let mut mimi_start = vec![];
        for s in &mimi_specs {
            let count: usize = s.shape.iter().product();
            mimi_start.push(Data::filled(&s.dtype, &s.fill, count)?.value(s.shape.clone())?);
        }
        let replace: &'static [(char, &'static str)] = &[
            ('"', ""),
            ('\u{201c}', ""),
            ('\u{201d}', ""),
            ('\u{201e}', ""),
            ('\u{ab}', ""),
            ('\u{bb}', ""),
            ('\u{2019}', "'"),
            ('\u{2018}', "'"),
            ('(', ""),
            (')', ""),
            ('[', ""),
            (']', ""),
            ('\u{2013}', ","),
        ];
        Ok(Self {
            text: session(&folder.join("text_conditioner.onnx"), threads)?,
            main: session(&folder.join("flow_lm_main_int8.onnx"), threads)?,
            flow: session(&folder.join("flow_lm_flow_int8.onnx"), threads)?,
            mimi: session(&folder.join("mimi_decoder_int8.onnx"), threads)?,
            spm: SentencePiece::load(&folder.join(tokenizer))?,
            flow_slots: flow_specs.into_iter().map(|s| s.slot).collect(),
            voice: voice_values,
            mimi_slots: mimi_specs.into_iter().map(|s| s.slot).collect(),
            mimi_start,
            latent_dim: num("latent_dim")? as usize,
            conditioning_dim: num("conditioning_dim")? as usize,
            frame_rate: num("frame_rate")?,
            replace,
            rng: Rng::seeded(),
        })
    }

    /// `text` spoken, each piece of audio (float, at `RATE`) handed to `out` as soon as it is
    /// decoded; `out` returning false stops. Returns how many samples were made.
    pub fn speak(&mut self, text: &str, mut out: impl FnMut(&[f32]) -> bool) -> Result<usize> {
        let text = self.clean(text);
        if text.is_empty() {
            return Ok(0);
        }
        let mut made = 0;
        for chunk in self.chunks(&text) {
            let (prompt, after_eos) = prepare(&chunk);
            let (n, go_on) = self.sentence(&prompt, after_eos, &mut out)?;
            made += n;
            if !go_on {
                break;
            }
        }
        Ok(made)
    }

    /// Quotes and brackets out, dashes as commas (as `pocket-tts` does for these languages).
    fn clean(&self, text: &str) -> String {
        let mut s = String::with_capacity(text.len());
        for c in text.chars() {
            match self.replace.iter().find(|(from, _)| *from == c) {
                Some((_, to)) => s.push_str(to),
                None => s.push(c),
            }
        }
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Sentences grouped while they fit `MAX_TOKENS_PER_CHUNK` ids (a longer one stays whole).
    fn chunks(&self, text: &str) -> Vec<String> {
        let mut sentences: Vec<String> = vec![];
        let mut cur = String::new();
        let chars: Vec<char> = text.chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            cur.push(c);
            let ends = matches!(c, '.' | '!' | '?' | '\u{2026}');
            let next_is_space = chars.get(i + 1).is_none_or(|n| n.is_whitespace());
            // "3.5" is no sentence end.
            let decimal = c == '.' && i > 0 && chars[i - 1].is_ascii_digit() && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit());
            if ends && next_is_space && !decimal {
                sentences.push(cur.trim().to_string());
                cur.clear();
            }
        }
        if !cur.trim().is_empty() {
            sentences.push(cur.trim().to_string());
        }
        let mut out: Vec<String> = vec![];
        let mut count = 0;
        for s in sentences {
            let n = self.spm.encode_ids(&s).len();
            match out.last_mut() {
                Some(last) if count + n <= MAX_TOKENS_PER_CHUNK => {
                    last.push(' ');
                    last.push_str(&s);
                    count += n;
                }
                _ => {
                    out.push(s);
                    count = n;
                }
            }
        }
        out
    }

    /// One chunk, from the voice's state. Returns the samples made and whether to go on.
    fn sentence(&mut self, prompt: &str, frames_after_eos: usize, out: &mut impl FnMut(&[f32]) -> bool) -> Result<(usize, bool)> {
        let ids = self.spm.encode_ids(prompt);
        let n = ids.len();
        if n == 0 {
            return Ok((0, true));
        }
        let embeddings: DynValue = {
            let input = Tensor::from_array(([1usize, n], ids))?;
            let mut o = self.text.run(vec![("token_ids", SessionInputValue::from(input))])?;
            o.remove("embeddings").ok_or_else(|| anyhow!("text_conditioner sem embeddings"))?
        };
        let no_text = Tensor::from_array(([1usize, 0, self.conditioning_dim], Vec::<f32>::new()))?.into_dyn();

        // The voice is read already; the text goes in with no audio yet.
        let none = Tensor::from_array(([1usize, 0, self.latent_dim], Vec::<f32>::new()))?.into_dyn();
        let (_, _, mut state) = run_main(&mut self.main, &self.flow_slots, &none, &embeddings, &self.voice)?;

        let limit = ((n as f64 / 3.0 + 2.0) * self.frame_rate).ceil() as usize;
        let mut mimi: Option<Vec<DynValue>> = None;
        // The first frame is "nothing before": NaN.
        let mut previous = vec![f32::NAN; self.latent_dim];
        let mut eos_at: Option<usize> = None;
        let mut made = 0usize;
        let std = TEMPERATURE.sqrt();
        for step in 0..limit {
            let input = Tensor::from_array(([1usize, 1, self.latent_dim], previous))?.into_dyn();
            let (conditioning, eos, next) = run_main(&mut self.main, &self.flow_slots, &input, &no_text, &state)?;
            state = next;
            if eos > EOS_THRESHOLD && eos_at.is_none() && step >= MIN_FRAMES_BEFORE_EOS {
                eos_at = Some(step);
            }
            if eos_at.is_some_and(|e| step >= e + frames_after_eos) {
                break;
            }

            let mut x: Vec<f32> = (0..self.latent_dim).map(|_| self.rng.normal() * std).collect();
            let dt = 1.0 / FLOW_STEPS as f32;
            for j in 0..FLOW_STEPS {
                let flow = {
                    let o = self.flow.run(vec![
                        ("c", SessionInputValue::from(Tensor::from_array(([1usize, self.conditioning_dim], conditioning.clone()))?)),
                        ("s", SessionInputValue::from(Tensor::from_array(([1usize, 1], vec![j as f32 * dt]))?)),
                        ("t", SessionInputValue::from(Tensor::from_array(([1usize, 1], vec![(j + 1) as f32 * dt]))?)),
                        ("x", SessionInputValue::from(Tensor::from_array(([1usize, self.latent_dim], x.clone()))?)),
                    ])?;
                    let (_, v) = o[0].try_extract_tensor::<f32>()?;
                    v.to_vec()
                };
                for (a, f) in x.iter_mut().zip(flow) {
                    *a += f * dt;
                }
            }

            let mut audio = {
                let latent = Tensor::from_array(([1usize, 1, self.latent_dim], x.clone()))?.into_dyn();
                let current = mimi.as_deref().unwrap_or(&self.mimi_start);
                let mut inputs: Vec<(String, SessionInputValue)> = vec![("latent".into(), (&latent).into())];
                for (slot, v) in self.mimi_slots.iter().zip(current) {
                    inputs.push((slot.input.clone(), v.into()));
                }
                let mut o = self.mimi.run(inputs)?;
                let audio = o[0].try_extract_tensor::<f32>()?.1.to_vec();
                let mut next = vec![];
                for slot in &self.mimi_slots {
                    next.push(o.remove(slot.output.as_str()).ok_or_else(|| anyhow!("mimi sem {}", slot.output))?);
                }
                drop(o);
                mimi = Some(next);
                audio
            };
            if made == 0 {
                let k = FADE_IN.min(audio.len());
                for (i, s) in audio[..k].iter_mut().enumerate() {
                    *s *= i as f32 / k as f32;
                }
            }
            made += audio.len();
            if !out(&audio) {
                return Ok((made, false));
            }
            previous = x;
        }
        Ok((made, true))
    }
}

/// One step of the transformer: (conditioning, end logit, the state after it).
fn run_main(main: &mut Session, slots: &[Slot], sequence: &DynValue, text: &DynValue, state: &[DynValue]) -> Result<(Vec<f32>, f32, Vec<DynValue>)> {
    let mut inputs: Vec<(String, SessionInputValue)> =
        vec![("sequence".into(), sequence.into()), ("text_embeddings".into(), text.into())];
    for (slot, v) in slots.iter().zip(state) {
        inputs.push((slot.input.clone(), v.into()));
    }
    let mut o = main.run(inputs)?;
    let conditioning = o["conditioning"].try_extract_tensor::<f32>()?.1.to_vec();
    let eos = o["eos_logit"].try_extract_tensor::<f32>()?.1.first().copied().unwrap_or(f32::NEG_INFINITY);
    let mut next = vec![];
    for slot in slots {
        next.push(o.remove(slot.output.as_str()).ok_or_else(|| anyhow!("flow_lm_main sem {}", slot.output))?);
    }
    Ok((conditioning, eos, next))
}

/// The text as the model was trained on it: one line, a capital first, ending in a sentence mark.
/// Also how many frames to let through after the end is heard (short prompts need more).
fn prepare(text: &str) -> (String, usize) {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let after_eos = if text.split(' ').count() <= 4 { 3 } else { 1 } + 2;
    let mut chars = text.chars();
    let mut text = match chars.next() {
        Some(first) if !first.is_uppercase() => first.to_uppercase().collect::<String>() + chars.as_str(),
        _ => text.clone(),
    };
    const CLOSERS: &[char] = &['"', '\'', '\u{201d}', '\u{2019}', ')', ']', '\u{bb}'];
    const WEAK: &[char] = &[',', ';', ':', '-', '\u{2013}', '\u{2014}'];
    let core = text.trim_end_matches(|c: char| CLOSERS.contains(&c) || c == ' ').to_string();
    let closers = text[core.len()..].trim().to_string();
    match core.chars().last() {
        None => {}
        Some(c) if matches!(c, '.' | '!' | '?' | '\u{2026}') => {}
        Some(c) if WEAK.contains(&c) => text = format!("{}.{closers}", core.trim_end_matches(|c: char| WEAK.contains(&c) || c == ' ')),
        Some(_) => text.push('.'),
    }
    (text, after_eos)
}

/// A small generator for the noise (xorshift, normal by Box-Muller).
struct Rng(u64);

impl Rng {
    fn seeded() -> Self {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0x9e37_79b9);
        Self(t | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn uniform(&mut self) -> f32 {
        // In (0, 1]: never 0, so the log below is finite.
        ((self.next() >> 40) as f32 + 1.0) / (1u64 << 24) as f32
    }

    fn normal(&mut self) -> f32 {
        let (u, v) = (self.uniform(), self.uniform());
        (-2.0 * u.ln()).sqrt() * (2.0 * std::f32::consts::PI * v).cos()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_prepared_as_pocket_tts_does() {
        assert_eq!(prepare("olá, tudo bem"), ("Olá, tudo bem.".to_string(), 5));
        assert_eq!(prepare("Isso é um teste com várias palavras aqui"), ("Isso é um teste com várias palavras aqui.".to_string(), 3));
        assert_eq!(prepare("Pronto?"), ("Pronto?".to_string(), 5));
        assert_eq!(prepare("então:"), ("Então.".to_string(), 5));
        assert_eq!(prepare("ele disse \"sim\""), ("Ele disse \"sim\".".to_string(), 5));
    }

    #[test]
    fn the_voice_cache_goes_into_the_start_of_the_models() {
        // [2, 3] into [2, 5] (filled with 9): each row's first three.
        let src = [1, 2, 3, 4, 5, 6];
        let mut dst = [9; 10];
        copy_overlap(&src, &[2, 3], &mut dst, &[2, 5]);
        assert_eq!(dst, [1, 2, 3, 9, 9, 4, 5, 6, 9, 9]);
    }

    #[test]
    fn noise_is_roughly_standard_normal() {
        let mut rng = Rng(12345);
        let xs: Vec<f32> = (0..20_000).map(|_| rng.normal()).collect();
        let mean = xs.iter().sum::<f32>() / xs.len() as f32;
        let var = xs.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / xs.len() as f32;
        assert!(mean.abs() < 0.05, "{mean}");
        assert!((var - 1.0).abs() < 0.05, "{var}");
    }

    /// Speaks sentences in each language into `ENTRELINHAS_TTS_DIR` (WAVs at 24 kHz) and prints
    /// the time to the first audio and the real-time factor.
    #[test]
    #[ignore]
    fn speaks_for_comparison() {
        let out_dir = PathBuf::from(std::env::var("ENTRELINHAS_TTS_DIR").expect("ENTRELINHAS_TTS_DIR"));
        let models = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("Entrelinhas").join("models");
        let lines = [
            ("pt", "pt1", "Bom dia a todos, obrigado por virem à reunião de hoje."),
            ("pt", "pt2", "Eu acho que a gente consegue entregar o relatório até sexta-feira, mas preciso confirmar com o financeiro."),
            ("pt", "pt3", "Pode repetir, por favor?"),
            ("es", "es1", "Buenos días, ¿podemos empezar la reunión ahora?"),
            ("es", "es2", "Creo que el presupuesto del próximo trimestre necesita una revisión más cuidadosa."),
            ("en", "en1", "Good morning everyone, thanks for joining the call today."),
            ("en", "en2", "I think we can ship the report by Friday, but I need to check with finance first."),
        ];
        for (lang, name, text) in lines {
            assert!(has(&models, lang), "sem voz local para {lang}");
            let started = std::time::Instant::now();
            let mut first: Option<f64> = None;
            let mut pcm: Vec<i16> = vec![];
            speak(&models, lang, text, |p| {
                first.get_or_insert(started.elapsed().as_secs_f64());
                pcm.extend(p);
            })
            .unwrap();
            let took = started.elapsed().as_secs_f64();
            let secs = pcm.len() as f64 / RATE as f64;
            println!("{name}\tfirst {:.3}s\ttotal {took:.2}s\taudio {secs:.2}s\trtf {:.2}", first.unwrap_or(0.0), took / secs.max(0.01));
            let spec = hound::WavSpec { channels: 1, sample_rate: RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
            let mut w = hound::WavWriter::create(out_dir.join(format!("{name}.wav")), spec).unwrap();
            for s in pcm {
                w.write_sample(s).unwrap();
            }
            w.finalize().unwrap();
        }
    }
}
