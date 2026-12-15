//! A Marian translation model (Helsinki's OPUS-MT) exported to ONNX, run on the app's ONNX
//! Runtime: the text is cut into pieces by the model's SentencePiece file, the encoder reads
//! them once, and the decoder writes the translation a piece at a time, each step given what
//! the last one left (greedy: the likeliest piece each time, which is what a draft has time
//! for). Ported from the old Entrelinhas' `MarianOnnx.cs`. Two layouts of the decoder are in
//! use and both are taken: one file for every step (`decoder_model_merged.onnx`, told by a flag
//! whether there is a past), or one for the first step and one for the rest.
//! The folder holds the .onnx files with source.spm, vocab.json and config.json as Hugging Face
//! exports have them. Not thread-safe: one translation at a time.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, anyhow};
use parakeet_rs::ort;
use ort::session::{Session, SessionInputValue};
use ort::value::{DynValue, Tensor};
use serde_json::Value;

use super::spm::{SPACE, SentencePiece};

pub struct Marian {
    encoder: Session,
    first: Session,
    /// None: `first` takes every step (the merged decoder).
    rest: Option<Session>,
    pieces: SentencePiece,
    ids: HashMap<String, i64>,
    words: Vec<String>,
    eos: i64,
    pad: i64,
    start: i64,
    unknown: i64,
    heads: usize,
    head_size: usize,
}

fn session(path: &Path, threads: usize) -> Result<Session> {
    let env = crate::models::stt::shared_ort_environment()?;
    let err = |e: ort::Error<ort::session::builder::SessionBuilder>| anyhow!("{e}");
    let builder = Session::builder(&env).map_err(|e| anyhow!("{e}"))?;
    let builder = builder.with_intra_threads(threads).map_err(err)?;
    let builder = builder.with_inter_threads(1).map_err(err)?;
    // Threads that wait for the next step by spinning kept a core and a half busy between drafts.
    let mut builder = builder.with_intra_op_spinning(false).map_err(err)?;
    builder
        .commit_from_file(path)
        .map_err(|e| anyhow!("{}: {e}", path.display()))
}

fn number(config: &Value, name: &str) -> Result<i64> {
    config
        .get(name)
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("config.json sem {name}"))
}

impl Marian {
    pub fn load(folder: &Path, threads: usize) -> Result<Self> {
        let encoder = session(&folder.join("encoder_model.onnx"), threads)?;
        let merged = folder.join("decoder_model_merged.onnx");
        let (first, rest) = if merged.is_file() {
            (session(&merged, threads)?, None)
        } else {
            (
                session(&folder.join("decoder_model.onnx"), threads)?,
                Some(session(&folder.join("decoder_with_past_model.onnx"), threads)?),
            )
        };
        let pieces = SentencePiece::load(&folder.join("source.spm"))?;
        let vocab = std::fs::read_to_string(folder.join("vocab.json")).context("vocab.json")?;
        let ids: HashMap<String, i64> = serde_json::from_str(&vocab).context("vocab.json")?;
        let size = ids.values().copied().max().unwrap_or(0) as usize + 1;
        let mut words = vec![String::new(); size];
        for (word, &id) in &ids {
            words[id as usize] = word.clone();
        }
        let config: Value = serde_json::from_str(&std::fs::read_to_string(folder.join("config.json")).context("config.json")?)?;
        let heads = number(&config, "decoder_attention_heads")? as usize;
        let head_size = number(&config, "d_model")? as usize / heads.max(1);
        Ok(Self {
            encoder,
            first,
            rest,
            pieces,
            eos: number(&config, "eos_token_id")?,
            pad: number(&config, "pad_token_id")?,
            start: number(&config, "decoder_start_token_id")?,
            unknown: ids.get("<unk>").copied().unwrap_or(1),
            ids,
            words,
            heads,
            head_size,
        })
    }

    /// Whether the model writes into the language `tag` names (">>pob<<": Brazilian Portuguese).
    pub fn knows(&self, tag: &str) -> bool {
        self.ids.contains_key(tag)
    }

    /// `text` translated into the language `tag` names (models with one target take "").
    pub fn translate(&mut self, text: &str, tag: &str) -> Result<String> {
        let mut source: Vec<i64> = vec![];
        if let Some(&id) = self.ids.get(tag) {
            source.push(id);
        }
        for piece in self.pieces.encode(text) {
            source.push(self.ids.get(&piece).copied().unwrap_or(self.unknown));
        }
        source.push(self.eos);
        let n = source.len();
        let mask = Tensor::from_array(([1usize, n], vec![1i64; n]))?;
        let hidden: DynValue = {
            let input = Tensor::from_array(([1usize, n], source))?;
            let mut out = self.encoder.run(vec![
                ("input_ids", SessionInputValue::from(input)),
                ("attention_mask", SessionInputValue::from(&mask)),
            ])?;
            out.remove("last_hidden_state").ok_or_else(|| anyhow!("encoder sem last_hidden_state"))?
        };

        // What each step leaves for the next ("present.N.decoder.key" → "past_key_values.N.decoder.key").
        let mut past: HashMap<String, DynValue> = HashMap::new();
        let mut written: Vec<i64> = vec![];
        let mut token = self.start;
        for step in 0..(2 * n + 10) {
            let session = match (&mut self.rest, step) {
                (Some(rest), s) if s > 0 => rest,
                _ => &mut self.first,
            };
            let input_names: Vec<String> = session.inputs().iter().map(|o| o.name().to_string()).collect();
            let output_names: Vec<String> = session.outputs().iter().map(|o| o.name().to_string()).collect();
            let mut inputs: Vec<(String, SessionInputValue)> = vec![];
            for name in &input_names {
                let value: SessionInputValue = match name.as_str() {
                    "input_ids" => Tensor::from_array(([1usize, 1], vec![token]))?.into(),
                    "encoder_attention_mask" => (&mask).into(),
                    "encoder_hidden_states" => (&hidden).into(),
                    "use_cache_branch" => Tensor::from_array(([1usize], vec![step > 0]))?.into(),
                    other => match past.get(other) {
                        Some(kept) => kept.into(),
                        // The merged decoder's first step: a past of no length.
                        None => Tensor::from_array(([1usize, self.heads, 0, self.head_size], Vec::<f32>::new()))?.into(),
                    },
                };
                inputs.push((name.clone(), value));
            }
            let mut out = session.run(inputs)?;
            let best = {
                let (shape, logits) = out[output_names[0].as_str()].try_extract_tensor::<f32>()?;
                let vocab = shape.last().copied().unwrap_or(0) as usize;
                let last = &logits[logits.len().saturating_sub(vocab)..];
                let mut best = 0usize;
                let mut top = f32::NEG_INFINITY;
                for (i, &v) in last.iter().enumerate() {
                    if i as i64 != self.pad && v > top {
                        top = v;
                        best = i;
                    }
                }
                best as i64
            };
            let mut next: Vec<(String, DynValue)> = vec![];
            for name in output_names.iter().skip(1) {
                let key = name.replace("present", "past_key_values");
                // The encoder's side never changes after the first step (and the merged decoder
                // hands back an empty one from then on): the first is kept.
                if step > 0 && key.contains(".encoder.") {
                    continue;
                }
                if let Some(v) = out.remove(name.as_str()) {
                    next.push((key, v));
                }
            }
            drop(out);
            past.extend(next);
            if best == self.eos {
                break;
            }
            written.push(best);
            token = best;
        }
        let text: String = written
            .iter()
            .filter_map(|&id| self.words.get(id as usize))
            .map(String::as_str)
            .collect();
        Ok(text.replace(SPACE, " ").trim().to_string())
    }
}
