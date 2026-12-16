#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use serde_json::json;
use tracing_subscriber::EnvFilter;

use entrelinhas::api::mcp_server::MCPServer;
use entrelinhas::app_state::AppState;
use entrelinhas::e2e_tour::run_visual_tour;
use entrelinhas::paths::AppPaths;
use entrelinhas::settings::SettingsManager;
use entrelinhas::win32::single_instance::{
    ask_running_instance_to_quit, ask_running_instance_to_show, listen_for_quit_requests, listen_for_show_requests,
    single_instance_mutex_name, SingleInstanceGuard,
};

fn init_logging() {
    // The log file lives in the data folder; without one (paths unresolved) only stderr is used.
    if let Ok(paths) = AppPaths::resolve() {
        entrelinhas::applog::open(&paths.logs_dir);
    }
    entrelinhas::applog::install_panic_hook();
    // An empty RUST_LOG (left by a script) would turn the log off; it counts as not set.
    let filter = std::env::var("RUST_LOG")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .and_then(|v| EnvFilter::try_new(v).ok())
        .unwrap_or_else(|| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(entrelinhas::applog::Tee)
        .try_init();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "Entrelinhas starting");
}

fn main() -> ExitCode {
    init_logging();

    let args: Vec<String> = std::env::args().collect();

    let open_url_arg: Option<String> = args
        .iter()
        .position(|a| a == "--open-url")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .or_else(|| {
            args.iter()
                .skip(1)
                .find(|a| {
                    let lower = a.to_ascii_lowercase();
                    lower.starts_with("entrelinhas://")
                })
                .cloned()
        });

    // The uninstaller's way to close the app without killing it (see `listen_for_quit_requests`).
    if args.iter().any(|a| a == "--quit") {
        return if ask_running_instance_to_quit() { ExitCode::SUCCESS } else { ExitCode::from(1) };
    }

    if args.iter().any(|a| a == "--mcp") {
        return match run_mcp_mode() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("MCP server error: {err}");
                ExitCode::from(1)
            }
        };
    }

    if let Some(pos) = args.iter().position(|a| a == "--transcribe-file") {
        let Some(wav_raw) = args.get(pos + 1) else {
            eprintln!("Usage: entrelinhas --transcribe-file <wav-path> [--model <id>] [--download-if-missing] [--save]");
            return ExitCode::from(2);
        };
        let model_id = args
            .iter()
            .position(|a| a == "--model")
            .and_then(|i| args.get(i + 1))
            .map(String::as_str);
        let download_if_missing = args.iter().any(|a| a == "--download-if-missing");
        let save = args.iter().any(|a| a == "--save");

        return match run_transcribe_cli(PathBuf::from(wav_raw), model_id, download_if_missing, save) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("Transcription failed: {err}");
                ExitCode::from(1)
            }
        };
    }

    if let Some(pos) = args.iter().position(|a| a == "--e2e-visual-tour") {
        let Some(out_raw) = args.get(pos + 1) else {
            eprintln!("Usage: entrelinhas --e2e-visual-tour <output-dir>");
            return ExitCode::from(2);
        };
        return match run_visual_tour_cli(PathBuf::from(out_raw)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("Visual tour failed: {err}");
                ExitCode::from(1)
            }
        };
    }

    match run_gui(open_url_arg) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let detail = format!("{err:#}");
            tracing::error!(error = %detail, "Entrelinhas could not start");
            entrelinhas::win32::window_chrome::show_fatal_error_dialog(
                "O Entrelinhas não abriu",
                &start_failure_message(&detail, entrelinhas::applog::log_dir().as_deref()),
            );
            ExitCode::from(1)
        }
    }
}

/// What the person sees when the app cannot open: the real error, WebView2 named only when the
/// error is about it, and where the log is.
fn start_failure_message(detail: &str, log_dir: Option<&std::path::Path>) -> String {
    let mut msg = format!("O Entrelinhas não conseguiu abrir.\n\nErro: {detail}");
    if detail.to_lowercase().contains("webview") {
        msg.push_str(
            "\n\nO erro é do Microsoft Edge WebView2, que mostra a janela do Entrelinhas. \
             Instale ou repare o WebView2 Runtime pelo site da Microsoft e abra de novo.",
        );
    }
    if let Some(dir) = log_dir {
        msg.push_str(&format!(
            "\n\nO registro com os detalhes está em:\n{}",
            dir.join(entrelinhas::applog::LOG_FILE).display()
        ));
    }
    msg
}

fn run_mcp_mode() -> anyhow::Result<()> {
    let paths = AppPaths::resolve().context("resolve Entrelinhas paths for MCP")?;
    let settings = SettingsManager::load(paths.clone())?;
    let hipaa = settings.snapshot().hipaa_mode;
    let settings_file = paths.settings_file();
    let server = MCPServer::with_settings_path(
        paths.db_path,
        paths.archive_dir,
        Some(settings_file),
        hipaa,
    );
    server.run_stdio()
}

fn run_transcribe_cli(
    wav_path: PathBuf,
    model_id: Option<&str>,
    download_if_missing: bool,
    save: bool,
) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("create Tokio runtime")?;
    let paths = AppPaths::resolve().context("resolve Entrelinhas paths")?;
    let state = AppState::new(paths, rt.handle().clone())?;
    let report = state.transcribe_wav_file_cli(&wav_path, model_id, download_if_missing, save)?;
    println!("{}", serde_json::to_string_pretty(&json!(report))?);
    Ok(())
}

fn run_visual_tour_cli(out_dir: PathBuf) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("create Tokio runtime")?;
    run_visual_tour(&out_dir, rt.handle().clone())
}

fn run_gui(open_url: Option<String>) -> anyhow::Result<()> {
    let _instance_guard =
        match SingleInstanceGuard::acquire(&single_instance_mutex_name()) {
            Ok(guard) => guard,
            Err(err) => {
                tracing::warn!(error = %err, "Single-instance mutex check failed; continuing");
                return run_gui_inner(open_url);
            }
        };
    if !_instance_guard.is_primary() {
        if let Some(ref raw_url) = open_url {
            if let Ok(paths) = AppPaths::resolve() {
                let _ = entrelinhas::commands::pairing::forward_deeplink_to_running_instance(
                    &paths.user_dir,
                    raw_url,
                );
            }
        }
        ask_running_instance_to_show();
        return Ok(());
    }
    run_gui_inner(open_url)
}

fn run_gui_inner(open_url: Option<String>) -> anyhow::Result<()> {
    entrelinhas::win32::shell::ensure_resonant_protocol_registered();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("create Tokio runtime")?;
    let paths = AppPaths::resolve().context("resolve Entrelinhas paths")?;
    let state = AppState::new(paths, rt.handle().clone())?;
    if let Some(raw_url) = open_url {
        state.handle_incoming_url(&raw_url);
    }
    state.recover_interrupted_meetings();
    state.start_update_checks();
    {
        let st = std::sync::Arc::clone(&state);
        listen_for_quit_requests(move || st.emit_host(entrelinhas::app_state::HostEvent::Quit));
    }
    {
        let st = std::sync::Arc::clone(&state);
        listen_for_show_requests(move || st.emit_host(entrelinhas::app_state::HostEvent::ShowMain { route: None }));
    }
    entrelinhas::ui::windows::run_gui_app(state, None)
}

#[cfg(test)]
mod tests {
    use super::start_failure_message;
    use std::path::Path;

    #[test]
    fn start_failure_names_webview_only_when_the_error_is_about_it() {
        let other = start_failure_message("resolve Entrelinhas paths: access denied", None);
        assert!(other.contains("access denied"));
        assert!(!other.contains("WebView2"));
        let webview = start_failure_message("create WebView: WebView2 runtime not found", None);
        assert!(webview.contains("WebView2 Runtime"));
    }

    #[test]
    fn start_failure_points_to_the_log() {
        let msg = start_failure_message("boom", Some(Path::new(r"C:\dados\logs")));
        assert!(msg.contains(r"C:\dados\logs\entrelinhas.log"));
    }
}
