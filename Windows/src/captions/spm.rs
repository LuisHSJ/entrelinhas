//! Just enough SentencePiece to feed a Marian (OPUS-MT) model: the pieces and their scores read
//! from the model's `.spm` file, and the unigram split (the likeliest cut of the text into known
//! pieces, by Viterbi). No normalization beyond spaces: the text comes from a recognizer and is
//! plain already.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};

/// A word's first piece starts with this ("▁"): SentencePiece's mark for a space.
pub const SPACE: char = '\u{2581}';

pub struct SentencePiece {
    /// Normal (and user-defined) pieces and their scores.
    pieces: HashMap<String, f32>,
    /// The longest piece, in chars.
    longest: usize,
    /// The score given to a char no piece covers (below every real piece).
    unknown_score: f32,
    /// Every piece's id: its place in the model file, control and unknown pieces counted.
    ids: HashMap<String, i64>,
    unknown_id: i64,
    /// Whether a char no piece covers is spelled as its UTF-8 bytes ("<0xC3>").
    byte_fallback: bool,
}

impl SentencePiece {
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("ler {}", path.display()))?;
        Self::parse(&bytes)
    }

    /// Reads the `ModelProto` protobuf: field 1 is each piece, itself a message with the text
    /// (1), score (2) and type (3: 1 normal, 2 unknown, 3 control, 4 user-defined, 5 unused,
    /// 6 byte).
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut pieces = HashMap::new();
        let mut longest = 1;
        let mut lowest = 0f32;
        let mut ids = HashMap::new();
        let (mut unknown_id, mut byte_fallback, mut index) = (0i64, false, 0i64);
        let mut r = Reader { b: bytes, at: 0 };
        while !r.done() {
            let (field, wire) = r.key()?;
            if field == 1 && wire == 2 {
                let msg = r.bytes()?;
                let mut p = Reader { b: msg, at: 0 };
                let (mut text, mut score, mut kind) = (String::new(), 0f32, 1u64);
                while !p.done() {
                    let (f, w) = p.key()?;
                    match (f, w) {
                        (1, 2) => text = String::from_utf8_lossy(p.bytes()?).into_owned(),
                        (2, 5) => score = f32::from_le_bytes(p.fixed4()?),
                        (3, 0) => kind = p.varint()?,
                        _ => p.skip(w)?,
                    }
                }
                lowest = lowest.min(score);
                match kind {
                    2 => unknown_id = index,
                    6 => byte_fallback = true,
                    _ => {}
                }
                ids.entry(text.clone()).or_insert(index);
                index += 1;
                if kind == 1 || kind == 4 {
                    longest = longest.max(text.chars().count());
                    pieces.insert(text, score);
                }
            } else {
                r.skip(wire)?;
            }
        }
        if pieces.is_empty() {
            bail!("modelo SentencePiece sem peças");
        }
        Ok(Self { pieces, longest, unknown_score: lowest - 10.0, ids, unknown_id, byte_fallback })
    }

    /// `text` cut into pieces, as SentencePiece does with its defaults: spaces become "▁", one
    /// goes in front, runs of spaces count as one, and no piece crosses a space.
    pub fn encode(&self, text: &str) -> Vec<String> {
        let mut out = vec![];
        for w in text.split_whitespace() {
            let mut s = String::with_capacity(w.len() + 3);
            s.push(SPACE);
            s.push_str(w);
            out.extend(self.encode_word(&s));
        }
        out
    }

    /// The likeliest cut of one word (its "▁" in front).
    fn encode_word(&self, s: &str) -> Vec<String> {
        let chars: Vec<(usize, char)> = s.char_indices().collect();
        let n = chars.len();
        let at = |i: usize| if i < n { chars[i].0 } else { s.len() };
        // best[i]: the best score of a cut of the first i chars, and where its last piece began.
        let mut best: Vec<(f32, usize)> = vec![(f32::NEG_INFINITY, 0); n + 1];
        best[0] = (0.0, 0);
        for i in 0..n {
            let (base, _) = best[i];
            if base == f32::NEG_INFINITY {
                continue;
            }
            let mut covered = false;
            for len in 1..=self.longest.min(n - i) {
                if let Some(&score) = self.pieces.get(&s[at(i)..at(i + len)]) {
                    covered |= len == 1;
                    let total = base + score;
                    if total > best[i + len].0 {
                        best[i + len] = (total, i);
                    }
                }
            }
            if !covered {
                let total = base + self.unknown_score;
                if total > best[i + 1].0 {
                    best[i + 1] = (total, i);
                }
            }
        }
        let mut out = vec![];
        let mut end = n;
        while end > 0 {
            let start = best[end].1;
            out.push(s[at(start)..at(end)].to_string());
            end = start;
        }
        out.reverse();
        out
    }
}

impl SentencePiece {
    /// `text` cut as `encode` cuts it, as the ids a model takes.
    pub fn encode_ids(&self, text: &str) -> Vec<i64> {
        let mut out = vec![];
        for piece in self.encode(text) {
            if let Some(&id) = self.ids.get(&piece) {
                out.push(id);
            } else if self.byte_fallback {
                for b in piece.as_bytes() {
                    out.push(self.ids.get(&format!("<0x{b:02X}>")).copied().unwrap_or(self.unknown_id));
                }
            } else {
                out.push(self.unknown_id);
            }
        }
        out
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn done(&self) -> bool {
        self.at >= self.b.len()
    }

    fn varint(&mut self) -> Result<u64> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let Some(&byte) = self.b.get(self.at) else { bail!("protobuf truncado") };
            self.at += 1;
            v |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(v);
            }
        }
        bail!("varint longo demais")
    }

    fn key(&mut self) -> Result<(u64, u64)> {
        let k = self.varint()?;
        Ok((k >> 3, k & 7))
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.b.len());
        let Some(end) = end else { bail!("protobuf truncado") };
        let out = &self.b[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn bytes(&mut self) -> Result<&'a [u8]> {
        let n = self.varint()? as usize;
        self.take(n)
    }

    fn fixed4(&mut self) -> Result<[u8; 4]> {
        Ok(self.take(4)?.try_into().unwrap_or([0; 4]))
    }

    fn skip(&mut self, wire: u64) -> Result<()> {
        match wire {
            0 => {
                self.varint()?;
            }
            1 => {
                self.take(8)?;
            }
            2 => {
                self.bytes()?;
            }
            5 => {
                self.take(4)?;
            }
            _ => bail!("protobuf: tipo {wire} desconhecido"),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(pieces: &[(&str, f32)]) -> Vec<u8> {
        let mut out = vec![];
        for (text, score) in pieces {
            let mut p = vec![0x0a, text.len() as u8];
            p.extend_from_slice(text.as_bytes());
            p.push(0x15);
            p.extend_from_slice(&score.to_le_bytes());
            p.extend_from_slice(&[0x18, 1]);
            out.push(0x0a);
            out.push(p.len() as u8);
            out.extend(p);
        }
        out
    }

    #[test]
    fn picks_the_likeliest_cut() {
        let spm = SentencePiece::parse(&model(&[
            ("▁", -2.0),
            ("▁hello", -1.0),
            ("▁hel", -0.5),
            ("lo", -3.0),
            ("▁world", -1.5),
            ("h", -5.0),
            ("e", -5.0),
            ("l", -5.0),
            ("o", -5.0),
        ]))
        .unwrap();
        assert_eq!(spm.encode("hello  world"), vec!["▁hello", "▁world"]);
        // An unknown char stands alone.
        assert_eq!(spm.encode("hellø"), vec!["▁hel", "l", "ø"]);
        // Ids are places in the file; a char no piece covers gets the unknown id (none here: 0).
        assert_eq!(spm.encode_ids("hello world"), vec![1, 4]);
        assert_eq!(spm.encode_ids("hellø"), vec![2, 7, 0]);
    }
}
