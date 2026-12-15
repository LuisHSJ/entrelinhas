//! The draft's models on this computer (about 1.4 GB): Helsinki's OPUS-MT "big" translators
//! from English and from the Romance languages, both told to write Brazilian Portuguese, and
//! NVIDIA's Nemotron 3.5 streaming recognizer (sherpa-onnx export). They live in the models
//! folder's `captions-draft` (`en`, `roa`, `hearing`), downloaded and checked by hash.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::models::catalog::ModelFileSpec;
use crate::models::downloader::{DownloadCancelToken, DownloadError, DownloadProgress, ModelDownloader};

pub struct DraftModel {
    pub folder: &'static str,
    source: &'static str,
    files: &'static [(&'static str, u64, &'static str)],
}

/// The hashes are of the files as first fetched (2026-11-25, by Entrelinhas 1): another
/// file under the same name is refused.
pub const MODELS: [DraftModel; 3] = [
    // ONNX export (8-bit) of Helsinki-NLP/opus-mt-tc-big-en-pt.
    DraftModel {
        folder: "en",
        source: "https://huggingface.co/Torick63/opus-mt-en-pt-onnx-int8/resolve/main/",
        files: &[
            ("encoder_model.onnx", 133_376_149, "a07403659d6447257887b068d09bf0f9da9bf1f9c87d1419011282886862a4ca"),
            ("decoder_model_merged.onnx", 215_921_204, "8ba1e2595bdb761ce09b97dad303609b4ced2629cb8e9e7fe319e94c909c5571"),
            ("source.spm", 802_741, "7a7fcf812cf03a5785daa35d4932bbbe69e7e605c0fe56fce5a3f731d6c355aa"),
            ("vocab.json", 1_380_764, "dad10ad0acbf34ad92af16cb37fd71732d2b73851274698d58c5439386b506a1"),
            ("config.json", 1_018, "c3ae3899dad2da54a46f0739a33858526c77f98ed19d5f1dd5328aef47e756b3"),
        ],
    },
    // ONNX export (8-bit) of Helsinki-NLP/opus-mt-tc-big-itc-itc (Spanish and its sisters).
    DraftModel {
        folder: "roa",
        source: "https://huggingface.co/TigreGotico/opus-mt-tc-big-itc-itc-onnx/resolve/main/int8/",
        files: &[
            ("encoder_model.onnx", 113_138_660, "dd29e901fdc0db38435d764c20ab4435d42c0c6fdc48585afc1c201f0c2adfe2"),
            ("decoder_model.onnx", 174_934_116, "d4583f84a094fe419422a72fa38c4061967c832b0387bcf2f73cfc219a1d5b8e"),
            ("decoder_with_past_model.onnx", 162_260_403, "69447041593291613ec62b23ef569ca4cf54caad2b9d9efbe7ee1c35eccdbe99"),
            ("source.spm", 810_819, "afade4a78a9e1c0853e1614f9f2f607d522fdceda4eceb510883b7954a287220"),
            ("vocab.json", 872_147, "97e992a0584e50448d276e2b57304f0f7eb566064716689feef445840736756e"),
            ("config.json", 1_018, "b5cd2dbe2a4d0fa6a0b32ae6a4fdacdd0cb14907c6fb0e5f3c5ca5068a44953a"),
        ],
    },
    // The sherpa-onnx project's own export, built for 160 ms steps: of the sizes on offer the
    // one that kept up on one thread.
    DraftModel {
        folder: "hearing",
        source: "https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-3.5-asr-streaming-0.6b-160ms-int8-2026-06-11/resolve/main/",
        files: &[
            ("encoder.int8.onnx", 657_601_518, "e1b39e5e16bef578a54ed2fba5f031438e000cc36c3ea2ca49d55699d5baebd4"),
            ("decoder.int8.onnx", 14_978_075, "19f9c98fc6d0a2c33a65a43b36fdb2e914c26c0aa9764be3aebc502a1e982fb0"),
            ("joiner.int8.onnx", 9_504_438, "4101c7c679a0bc30483794b27a059e34e79232aa2068d78d51231a22c8b0d7ce"),
            ("tokens.txt", 131_440, "729cc103155bafa785f9cd45746cd41cabe97eab7182fc04d594129587958f8a"),
        ],
    },
];

pub fn root(models_dir: &Path) -> PathBuf {
    models_dir.join("captions-draft")
}

pub fn total_bytes() -> u64 {
    MODELS.iter().flat_map(|m| m.files.iter()).map(|f| f.1).sum()
}

/// Every file there with its size (the hash was checked when it came).
pub fn installed(models_dir: &Path) -> bool {
    let root = root(models_dir);
    MODELS.iter().all(|m| {
        m.files.iter().all(|(name, size, _)| {
            std::fs::metadata(root.join(m.folder).join(name)).map(|md| md.len() == *size).unwrap_or(false)
        })
    })
}

/// Fetches what is missing (each file checked by its hash). `progress` gets the bytes done out
/// of the total.
pub async fn install(
    downloader: &ModelDownloader,
    models_dir: &Path,
    cancel: DownloadCancelToken,
    progress: Arc<dyn Fn(u64, u64) + Send + Sync>,
) -> Result<(), DownloadError> {
    let root = root(models_dir);
    let total = total_bytes();
    let mut before = 0u64;
    for m in &MODELS {
        let dir = root.join(m.folder);
        let specs: Vec<ModelFileSpec> = m
            .files
            .iter()
            .map(|(name, size, sha)| ModelFileSpec {
                relative_path: (*name).into(),
                url: format!("{}{}", m.source, name),
                expected_bytes: *size,
                sha256: Some((*sha).into()),
            })
            .collect();
        let group: u64 = m.files.iter().map(|f| f.1).sum();
        let p = Arc::clone(&progress);
        let base = before;
        let on: Arc<dyn Fn(DownloadProgress) + Send + Sync> =
            Arc::new(move |d: DownloadProgress| p(base + d.completed_bytes.min(group), total));
        downloader.download_files(&dir, &specs, cancel.clone(), Some(on)).await?;
        before += group;
        progress(before, total);
    }
    Ok(())
}

pub fn remove(models_dir: &Path) -> std::io::Result<()> {
    let root = root(models_dir);
    if root.exists() {
        std::fs::remove_dir_all(root)?;
    }
    Ok(())
}

