//! Writes a meeting's notes with the Entrelinhas' own AI, through the app's own code
//! (`AppState::synthesize_meeting_notes_async`), in a throwaway data folder.
//!   ata_local <transcript.md> <12b|e4b> <models folder> <out.md> [template id, such as formal]
//! The transcript is the app's Markdown ("**Participante 1** (0:40)\ntext"). The model files are
//! hard-linked from <models folder> (where `testes-locais` keeps them) into `app-dados-<model>` in
//! the current folder; `ENTRELINHAS_LLAMA_DIR` says where llama-server.exe is.

use std::path::Path;
use std::time::Instant;

use entrelinhas::app_state::AppState;
use entrelinhas::meetings::{MeetingSummaryStyle, MeetingTranscriptLine};
use entrelinhas::paths::AppPaths;

const FILES: [(&str, &str); 3] = [
    ("12b", "gemma-4-12b-it-qat-q4_0.gguf"),
    ("12b", "gemma-4-12B-it-qat-assistant-MTP-Q4_0.gguf"),
    ("e4b", "gemma-4-E4B_q4_0-it.gguf"),
];

fn lines_from_md(md: &str) -> Vec<MeetingTranscriptLine> {
    let mut out = Vec::new();
    let mut who: Option<(String, f64)> = None;
    let mut said = String::new();
    let flush = |who: &Option<(String, f64)>, said: &mut String, out: &mut Vec<MeetingTranscriptLine>| {
        if let Some((w, at)) = who {
            if !said.trim().is_empty() {
                out.push(MeetingTranscriptLine { speaker_label: w.clone(), text: said.split_whitespace().collect::<Vec<_>>().join(" "), offset_seconds: *at });
            }
        }
        said.clear();
    };
    for line in md.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("**") {
            if let Some((name, tail)) = rest.split_once("** (") {
                if let Some((mm, ss)) = tail.trim_end_matches(')').split_once(':') {
                    if let (Ok(m), Ok(s)) = (mm.parse::<f64>(), ss.parse::<f64>()) {
                        flush(&who, &mut said, &mut out);
                        who = Some((name.to_string(), m * 60.0 + s));
                        continue;
                    }
                }
            }
        }
        if who.is_some() {
            said.push(' ');
            said.push_str(t);
        }
    }
    flush(&who, &mut said, &mut out);
    out
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    anyhow::ensure!((5..=6).contains(&args.len()), "uso: ata_local <transcrição.md> <12b|e4b> <pasta dos modelos> <saída.md> [modelo de ata]");
    let (src, id, models, out) = (&args[1], args[2].as_str(), Path::new(&args[3]), &args[4]);
    let data = std::env::current_dir()?.join(format!("app-dados-{id}"));
    // Safety: set before any thread starts.
    unsafe { std::env::set_var("ENTRELINHAS_DATA_DIR", &data) };

    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new("warn,entrelinhas::ai=info,entrelinhas::app_state=info"))
        .init();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    let paths = AppPaths::resolve()?;
    let dir = paths.models_dir.join("local-ai").join(id);
    std::fs::create_dir_all(&dir)?;
    for (_, name) in FILES.iter().filter(|(m, _)| *m == id) {
        let to = dir.join(name);
        if !to.exists() {
            std::fs::hard_link(models.join(name), &to)?;
        }
    }
    let state = rt.block_on(async { AppState::new(paths, tokio::runtime::Handle::current()) })?;
    state.settings.update(|s| {
        s.ai_processing_mode = "local_ai".into();
        s.local_ai_provider_preset = "entrelinhas".into();
        s.local_ai_builtin_model = id.into();
        s.meeting_summarization_enabled = true;
    })?;

    let lines = lines_from_md(&std::fs::read_to_string(src)?);
    let template = state.template_store.read().unwrap().template_for(args.get(5).map(String::as_str));
    println!("{} falas · modelo {} · {}", lines.len(), template.name, id);
    let started = Instant::now();
    let notes = rt.block_on(state.synthesize_meeting_notes_async(
        "Reunião",
        &lines,
        "",
        &template,
        MeetingSummaryStyle::DetailedNotes,
    ));
    let secs = started.elapsed().as_secs();
    println!("{secs} s · {:?} · título sugerido: {:?}", notes.engine_name, notes.suggested_title);
    println!("tarefas: {}", notes.action_items.len());
    std::fs::write(out, format!("<!-- {secs} s · {:?} -->\n{}", notes.engine_name, notes.enhanced_notes))?;
    rt.block_on(entrelinhas::ai::local::stop());
    Ok(())
}
