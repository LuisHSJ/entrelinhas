//! The Entrelinhas' own local AI: Google's Gemma 4 (QAT, 4 bits) run by llama.cpp's server, which
//! ships with the app (`llama\llama-server.exe`). The server is started when a meeting needs it,
//! on a free port of 127.0.0.1, and stopped after a few idle minutes or when the app closes.
//!
//! Measured on four recordings (pt, en, es; 21 to 48 minutes): the 12B with its MTP drafter named
//! every speaker right and wrote no invented task once `meetings::local_notes` filtered them; the
//! E4B is lighter and as good in Portuguese and English, but misses names more in Spanish. The E2B
//! couldn't name anyone, so it isn't offered.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::models::catalog::ModelFileSpec;
use crate::models::downloader::{DownloadCancelToken, DownloadError, DownloadProgress, ModelDownloader};

struct ModelFile {
    name: &'static str,
    url: &'static str,
    size: u64,
    sha256: &'static str,
}

pub struct LocalModel {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// Memory (GB) from which this model is the one recommended.
    pub recommended_from_gb: u64,
    files: &'static [ModelFile],
    /// The MTP drafter among `files`: speculative decoding, twice as fast on an Intel Arc 140V.
    drafter: Option<&'static str>,
}

/// Pinned to a revision and checked by hash (as fetched on 2026-12-09 for the tests).
pub const MODELS: [LocalModel; 2] = [
    LocalModel {
        id: "12b",
        name: "Gemma 4 12B",
        description: "A melhor ata local: acerta quem é quem e não inventa tarefas. Para PCs com 24 GB de memória ou mais e uma boa placa de vídeo.",
        recommended_from_gb: 24,
        files: &[
            ModelFile {
                name: "gemma-4-12b-it-qat-q4_0.gguf",
                url: "https://huggingface.co/google/gemma-4-12B-it-qat-q4_0-gguf/resolve/29d097773436b69ff9feafd636ab4cf873786537/gemma-4-12b-it-qat-q4_0.gguf",
                size: 6_975_879_296,
                sha256: "93567e57a8fe10b23569b9d9ec38cd005deedf71e29477c421a4b83f418a538b",
            },
            ModelFile {
                name: "gemma-4-12B-it-qat-assistant-MTP-Q4_0.gguf",
                url: "https://huggingface.co/ysong21/gemma-4-12B-it-qat-assistant-MTP-Q4_0-GGUF/resolve/1eff2fa0af45a185f4a236902e1a89544a8ef8cb/gemma-4-12B-it-qat-assistant-MTP-Q4_0.gguf",
                size: 322_913_920,
                sha256: "11d666fcab5284a4a333a4785f26dd72588855c07d7522331439f9aca7fee84e",
            },
        ],
        drafter: Some("gemma-4-12B-it-qat-assistant-MTP-Q4_0.gguf"),
    },
    LocalModel {
        id: "e4b",
        name: "Gemma 4 E4B",
        description: "Mais leve, boa em português e inglês; erra mais os nomes em espanhol. Para PCs com 12 a 24 GB, ou sem uma boa placa de vídeo.",
        recommended_from_gb: 0,
        files: &[ModelFile {
            name: "gemma-4-E4B_q4_0-it.gguf",
            url: "https://huggingface.co/google/gemma-4-E4B-it-qat-q4_0-gguf/resolve/4b4a2c1d584be7264f87aac328a1bc739ce81b6c/gemma-4-E4B_q4_0-it.gguf",
            size: 5_154_941_280,
            sha256: "676c35070db6dbe52f93e9c864ee0fba4eddea94b9c875d9cb10daff453fbaee",
        }],
        drafter: None,
    },
];

/// Tokens of context the server opens: a 50-minute meeting, its notes and the instructions.
pub const CONTEXT_TOKENS: u32 = 32_768;
/// Characters of transcript per request (about 16k tokens of Portuguese), so the notes fit too.
pub const TRANSCRIPT_BUDGET: usize = 60_000;
/// Characters of meeting sent with a question. Someone is waiting for the answer, and a processor
/// reads some 90 tokens a second: the whole hour would take three minutes before the first word.
pub fn question_budget() -> usize {
    if CARD_FAILED.load(Ordering::SeqCst) {
        return 16_000;
    }
    match graphics() {
        Graphics::Strong => TRANSCRIPT_BUDGET,
        Graphics::Modest => 30_000,
        Graphics::None => 16_000,
    }
}

/// Below this much memory a model may not fit next to Windows and the apps.
pub const LOW_MEMORY_GB: u64 = 12;

pub fn model(id: &str) -> Option<&'static LocalModel> {
    MODELS.iter().find(|m| m.id == id)
}

impl LocalModel {
    pub fn size_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    fn dir(&self, models_dir: &Path) -> PathBuf {
        root(models_dir).join(self.id)
    }

    /// Every file there with its size (the hash was checked when it came).
    pub fn installed(&self, models_dir: &Path) -> bool {
        let dir = self.dir(models_dir);
        self.files
            .iter()
            .all(|f| std::fs::metadata(dir.join(f.name)).map(|md| md.len() == f.size).unwrap_or(false))
    }

    fn main_file(&self, models_dir: &Path) -> PathBuf {
        let main = self.files.iter().find(|f| Some(f.name) != self.drafter).map_or("", |f| f.name);
        self.dir(models_dir).join(main)
    }
}

fn root(models_dir: &Path) -> PathBuf {
    models_dir.join("local-ai")
}

/// This computer's memory, in whole GB (rounded up: "16 GB" machines report a bit less).
pub fn memory_gb() -> u64 {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        let mut st = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        if GlobalMemoryStatusEx(&mut st).is_ok() {
            return st.ullTotalPhys.div_ceil(1 << 30);
        }
    }
    0
}

/// The model for this computer: the 12B from 24 GB of memory with a graphics card that can carry
/// it, the E4B otherwise.
pub fn recommended(memory_gb: u64, card: Graphics) -> &'static LocalModel {
    MODELS
        .iter()
        .filter(|m| memory_gb >= m.recommended_from_gb && (m.drafter.is_none() || card == Graphics::Strong))
        .max_by_key(|m| m.recommended_from_gb)
        .unwrap_or(&MODELS[MODELS.len() - 1])
}

/// The model in use: the chosen one, else the recommended, else whichever is already here (so a
/// recommendation that changes doesn't ask for another download).
pub fn selected(chosen: &str, models_dir: &Path) -> &'static LocalModel {
    model(chosen).unwrap_or_else(|| {
        let best = recommended(memory_gb(), graphics());
        if best.installed(models_dir) {
            return best;
        }
        MODELS.iter().find(|m| m.installed(models_dir)).unwrap_or(best)
    })
}

/// What this computer's graphics can do for the AI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Graphics {
    /// Runs the 12B well.
    Strong,
    /// Helps, but is small or an old integrated one.
    Modest,
    /// Nothing llama.cpp can use: everything on the processor.
    None,
}

/// MiB a card needs for most of the 12B to fit in it.
const STRONG_FROM_MIB: u64 = 7_500;

/// Reads `llama-server --list-devices` ("  Vulkan0: Intel(R) Arc(TM) 140V GPU (16GB) (18376 MiB,
/// 17608 MiB free)"). The older integrated graphics report half the computer's memory as theirs,
/// so they are told by name.
fn graphics_in(listing: &str) -> Graphics {
    const INTEGRATED: [&str; 5] = ["uhd graphics", "hd graphics", "iris", "radeon(tm) graphics", "radeon graphics"];
    const SOFTWARE: [&str; 3] = ["llvmpipe", "swiftshader", "basic render"];
    let mut best = Graphics::None;
    for line in listing.lines().filter(|l| l.contains(" MiB")) {
        let low = line.to_lowercase();
        if SOFTWARE.iter().any(|s| low.contains(s)) {
            continue;
        }
        let mib: u64 = low
            .rsplit('(')
            .next()
            .and_then(|tail| tail.split_whitespace().next())
            .and_then(|n| n.parse().ok())
            .unwrap_or(0);
        if mib >= STRONG_FROM_MIB && !INTEGRATED.iter().any(|s| low.contains(s)) {
            return Graphics::Strong;
        }
        best = Graphics::Modest;
    }
    best
}

/// Asked once, of the same server that will run the model. Without a server there is nothing to
/// choose for, and the memory alone decides, as before.
pub fn graphics() -> Graphics {
    static SEEN: OnceLock<Graphics> = OnceLock::new();
    *SEEN.get_or_init(|| {
        if crate::models::stt::graphics_turned_off() {
            return Graphics::None;
        }
        let Some(exe) = server_exe() else { return Graphics::Strong };
        let found = list_devices(&exe).map_or(Graphics::None, |text| graphics_in(&text));
        tracing::info!(?found, "local AI: graphics");
        found
    })
}

/// Bounded: a broken graphics driver can hang whoever asks.
fn list_devices(exe: &Path) -> Option<String> {
    use std::io::Read as _;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--list-devices").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().ok()?;
    let started = Instant::now();
    while matches!(child.try_wait(), Ok(None)) {
        if started.elapsed() > Duration::from_secs(8) {
            let _ = child.kill();
            return None;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let mut text = String::new();
    child.stdout.take()?.read_to_string(&mut text).ok()?;
    Some(text)
}

/// Where llama.cpp's server is: `llama\` next to the app, or `ENTRELINHAS_LLAMA_DIR`.
pub fn server_exe() -> Option<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = crate::paths::dev_env("ENTRELINHAS_LLAMA_DIR") {
        dirs.push(PathBuf::from(dir));
    }
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        dirs.push(exe_dir.join("llama"));
    }
    dirs.into_iter()
        .map(|d| d.join("llama-server.exe"))
        .find(|p| p.is_file())
        .map(|p| std::path::absolute(&p).unwrap_or(p))
}

/// What a request needs to run on the built-in AI.
#[derive(Debug, Clone)]
pub struct Builtin {
    pub model_id: String,
    pub name: String,
    pub server: Option<PathBuf>,
    pub model: PathBuf,
    pub drafter: Option<PathBuf>,
    pub log: PathBuf,
    /// Why it can't run yet, in words for the user (`None`: ready).
    pub missing: Option<String>,
}

impl Builtin {
    /// The chosen model (`""`: see `selected`).
    pub fn resolve(chosen: &str, models_dir: &Path, logs_dir: &Path) -> Self {
        let m = selected(chosen, models_dir);
        let server = server_exe();
        let missing = if !m.installed(models_dir) {
            Some(format!("Baixe o {} em Configurações › IA.", m.name))
        } else if server.is_none() {
            Some("O servidor de IA local não veio com esta instalação do Entrelinhas.".to_string())
        } else {
            None
        };
        Self {
            model_id: m.id.to_string(),
            name: m.name.to_string(),
            server,
            model: m.main_file(models_dir),
            drafter: m.drafter.map(|d| m.dir(models_dir).join(d)),
            log: logs_dir.join("ia-local.log"),
            missing,
        }
    }
}

// ── downloads ────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default)]
pub struct InstallState {
    /// The model being fetched, with the bytes done out of the total.
    pub installing: Option<(String, u64, u64)>,
    /// The last download that failed: model and why.
    pub error: Option<(String, String)>,
    cancel: Option<DownloadCancelToken>,
}

pub fn install_state() -> &'static Mutex<InstallState> {
    static STATE: OnceLock<Mutex<InstallState>> = OnceLock::new();
    STATE.get_or_init(Default::default)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Claims the download slot for `id` (false when another download is running).
pub fn begin_install(id: &str) -> Option<DownloadCancelToken> {
    let mut st = lock(install_state());
    if st.installing.is_some() {
        return None;
    }
    let total = model(id)?.size_bytes();
    let cancel = DownloadCancelToken::new();
    st.installing = Some((id.to_string(), 0, total));
    st.error = None;
    st.cancel = Some(cancel.clone());
    Some(cancel)
}

pub fn cancel_install() {
    if let Some(c) = lock(install_state()).cancel.as_ref() {
        c.cancel();
    }
}

/// Fetches the model's files (each checked by its hash), then frees the download slot.
pub async fn install(
    downloader: &ModelDownloader,
    models_dir: &Path,
    id: &str,
    cancel: DownloadCancelToken,
    progress: Arc<dyn Fn() + Send + Sync>,
) -> Result<(), DownloadError> {
    let Some(m) = model(id) else {
        lock(install_state()).installing = None;
        return Ok(());
    };
    let specs: Vec<ModelFileSpec> = m
        .files
        .iter()
        .map(|f| ModelFileSpec {
            relative_path: f.name.into(),
            url: f.url.into(),
            expected_bytes: f.size,
            sha256: Some(f.sha256.into()),
        })
        .collect();
    let total = m.size_bytes();
    let p = Arc::clone(&progress);
    let on: Arc<dyn Fn(DownloadProgress) + Send + Sync> = Arc::new(move |d: DownloadProgress| {
        if let Some((_, done, _)) = lock(install_state()).installing.as_mut() {
            *done = d.completed_bytes.min(total);
        }
        p();
    });
    let result = downloader.download_files(&m.dir(models_dir), &specs, cancel, Some(on)).await;
    {
        let mut st = lock(install_state());
        st.installing = None;
        st.cancel = None;
        // Cancelling is the user's choice, not a failure to show in red.
        st.error = result
            .as_ref()
            .err()
            .filter(|e| !matches!(e, DownloadError::Cancelled))
            .map(|e| (id.to_string(), e.to_string()));
    }
    progress();
    result
}

/// A request is being answered now (an ata being written, a question).
pub fn is_busy() -> bool {
    IN_FLIGHT.load(Ordering::SeqCst) > 0
}

/// Bytes on disk of a model that is not whole: what a cancelled or failed download left.
pub fn leftover_bytes(models_dir: &Path, id: &str) -> u64 {
    let Some(m) = model(id).filter(|m| !m.installed(models_dir)) else { return 0 };
    std::fs::read_dir(m.dir(models_dir))
        .map(|entries| entries.flatten().filter_map(|e| e.metadata().ok()).filter(|md| md.is_file()).map(|md| md.len()).sum())
        .unwrap_or(0)
}

pub fn remove(models_dir: &Path, id: &str) -> std::io::Result<()> {
    if let Some(m) = model(id) {
        let dir = m.dir(models_dir);
        if lock(install_state()).installing.as_ref().is_some_and(|(i, _, _)| i == id) {
            return Err(std::io::Error::other("Espere o download terminar."));
        }
        if dir.exists() {
            std::fs::remove_dir_all(dir)?;
        }
    }
    Ok(())
}

// ── the server ───────────────────────────────────────────────────────────────────────────────

/// Minutes without a request before the server is stopped (it holds GBs of memory).
const IDLE: Duration = Duration::from_secs(5 * 60);
/// Opening a 7 GB model from a slow disk can take minutes.
const LOAD_WAIT: Duration = Duration::from_secs(10 * 60);

struct Running {
    child: tokio::process::Child,
    port: u16,
    model: PathBuf,
    on: RunsOn,
}

/// Where the model is put.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunsOn {
    /// As much of it as fits in the graphics card, the rest in memory (llama.cpp works it out).
    /// On an Arc 140V it is as fast as asking for all of it, and a card with 3 GB free still
    /// writes the E4B's notes at almost full speed.
    Card,
    Processor,
}

/// The graphics card let the server down (a driver that crashes, memory it didn't have): the
/// processor does the work until the app is opened again.
static CARD_FAILED: AtomicBool = AtomicBool::new(false);

fn runs_on() -> RunsOn {
    if CARD_FAILED.load(Ordering::SeqCst) || crate::models::stt::graphics_turned_off() {
        RunsOn::Processor
    } else {
        RunsOn::Card
    }
}

fn server() -> &'static tokio::sync::Mutex<Option<Running>> {
    static SERVER: OnceLock<tokio::sync::Mutex<Option<Running>>> = OnceLock::new();
    SERVER.get_or_init(|| tokio::sync::Mutex::new(None))
}

static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// What the app does around the server, which holds GBs: free what it can before one starts (the
/// speech model, a GB or two, is reloaded by the next dictation) and get it back once it stops.
pub struct ServerHooks {
    pub before_start: Box<dyn Fn() + Send + Sync>,
    pub after_stop: Box<dyn Fn() + Send + Sync>,
}

static HOOKS: OnceLock<ServerHooks> = OnceLock::new();

/// Set once, at launch.
pub fn set_hooks(hooks: ServerHooks) {
    let _ = HOOKS.set(hooks);
}

/// Off the async threads: freeing the speech model waits for a dictation being transcribed.
async fn run_hook(which: fn(&ServerHooks) -> &(dyn Fn() + Send + Sync)) {
    if HOOKS.get().is_some() {
        let _ = tokio::task::spawn_blocking(move || {
            if let Some(h) = HOOKS.get() {
                which(h)();
            }
        })
        .await;
    }
}

fn last_used() -> &'static Mutex<Instant> {
    static AT: OnceLock<Mutex<Instant>> = OnceLock::new();
    AT.get_or_init(|| Mutex::new(Instant::now()))
}

/// Whether the server is up now (for the settings page).
pub fn is_running() -> bool {
    server().try_lock().map(|g| g.is_some()).unwrap_or(true)
}

/// A request in progress: the server isn't stopped while one is held.
struct Lease;

impl Lease {
    fn take() -> Self {
        IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        Lease
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        *lock(last_used()) = Instant::now();
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The port of a server with `b`'s model, starting one (and waiting for the model to load) if needed.
async fn ensure(b: &Builtin) -> anyhow::Result<u16> {
    if let Some(why) = &b.missing {
        anyhow::bail!("{why}");
    }
    let exe = b.server.clone().ok_or_else(|| anyhow::anyhow!("servidor de IA local ausente"))?;
    let mut guard = server().lock().await;
    if let Some(r) = guard.as_mut() {
        if r.model == b.model && matches!(r.child.try_wait(), Ok(None)) {
            return Ok(r.port);
        }
        let _ = r.child.start_kill();
        *guard = None;
    }
    run_hook(|h| &*h.before_start).await;
    let on = runs_on();
    let running = match launch(b, &exe, on).await {
        Err(err) if on == RunsOn::Card => {
            tracing::warn!(error = %err, "local AI: the server didn't open with the graphics card; trying the processor");
            let running = launch(b, &exe, RunsOn::Processor).await?;
            CARD_FAILED.store(true, Ordering::SeqCst);
            running
        }
        other => other?,
    };
    let port = running.port;
    *guard = Some(running);
    *lock(last_used()) = Instant::now();
    start_reaper();
    Ok(port)
}

/// Starts a server and waits for the model to open.
async fn launch(b: &Builtin, exe: &Path, on: RunsOn) -> anyhow::Result<Running> {
    let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let mut cmd = tokio::process::Command::new(exe);
    cmd.arg("-m").arg(&b.model);
    cmd.args(["-c", &CONTEXT_TOKENS.to_string(), "-np", "1", "--jinja", "--no-webui"]);
    cmd.args(["--host", "127.0.0.1", "--port", &port.to_string()]);
    if on == RunsOn::Processor {
        cmd.args(["--device", "none"]);
    }
    if let Some(d) = &b.drafter {
        cmd.arg("-md").arg(d);
        cmd.args(["--spec-type", "draft-mtp", "--spec-draft-n-max", "4"]);
    }
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    if let Some(dir) = b.log.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let log = std::fs::File::create(&b.log)?;
    cmd.stdout(log.try_clone()?).stderr(log).stdin(std::process::Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd.spawn()?;
    tie_to_app(&child);
    tracing::info!(port, ?on, model = %b.model.display(), "local AI: starting the server");

    let started = Instant::now();
    let client = reqwest::Client::builder().timeout(Duration::from_secs(3)).build()?;
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            // The reason comes some lines before the last ones.
            let tail = log_tail(&b.log, 12);
            tracing::warn!(%status, %tail, "local AI: the server closed while opening the model");
            anyhow::bail!("{}", closed_reason(&tail));
        }
        if let Ok(r) = client.get(format!("http://127.0.0.1:{port}/health")).send().await {
            if r.status().is_success() {
                break;
            }
        }
        if started.elapsed() > LOAD_WAIT {
            let _ = child.start_kill();
            anyhow::bail!("o modelo demorou demais para abrir");
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    tracing::info!(port, secs = started.elapsed().as_secs(), "local AI: server ready");
    Ok(Running { child, port, model: b.model.clone(), on })
}

/// Why the server closed, in words for the user.
fn closed_reason(tail: &str) -> String {
    let low = tail.to_lowercase();
    if ["failed to allocate", "unable to allocate", "alloc_buffer", "out of memory"].iter().any(|s| low.contains(s)) {
        "não há memória livre para o modelo. Feche outros programas e tente de novo".to_string()
    } else {
        "o servidor de IA local fechou ao abrir o modelo. Apague o modelo e baixe de novo; se continuar, veja o registro ia-local.log".to_string()
    }
}

/// Whether the server closed by itself while answering; it is then forgotten, and if it was using
/// the graphics card the next one won't.
async fn closed_while_answering() -> Option<RunsOn> {
    // The connection can drop a moment before the process is gone.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mut guard = server().lock().await;
    let r = guard.as_mut()?;
    if matches!(r.child.try_wait(), Ok(None)) {
        return None;
    }
    let on = r.on;
    *guard = None;
    if on == RunsOn::Card {
        CARD_FAILED.store(true, Ordering::SeqCst);
    }
    Some(on)
}

fn log_tail(path: &Path, count: usize) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(count)..].join(" | ")
}

/// Stops the server once nobody used it for `IDLE`.
fn start_reaper() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    tokio::spawn(async {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            if IN_FLIGHT.load(Ordering::SeqCst) > 0 || lock(last_used()).elapsed() < IDLE {
                continue;
            }
            let mut guard = server().lock().await;
            if let Some(mut r) = guard.take() {
                tracing::info!("local AI: idle, stopping the server");
                let _ = r.child.kill().await;
                drop(guard);
                run_hook(|h| &*h.after_stop).await;
            }
        }
    });
}

/// Stops the server now (when the model is removed or swapped).
pub async fn stop() {
    let stopped = server().lock().await.take();
    if let Some(mut r) = stopped {
        let _ = r.child.kill().await;
        run_hook(|h| &*h.after_stop).await;
    }
}

/// The server dies with the app, even if the app crashes: it joins a job that is killed when the
/// app's handle to it closes.
#[cfg(windows)]
fn tie_to_app(child: &tokio::process::Child) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    static JOB: OnceLock<Option<usize>> = OnceLock::new();
    let job = JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(None, windows::core::PCWSTR::null()).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
        .ok()?;
        Some(job.0 as usize)
    });
    if let (Some(job), Some(handle)) = (job, child.raw_handle()) {
        unsafe {
            let _ = AssignProcessToJobObject(HANDLE(*job as *mut _), HANDLE(handle));
        }
    }
}

#[cfg(not(windows))]
fn tie_to_app(_: &tokio::process::Child) {}

/// Said when the text given is more than the model can read at once; the notes are then redone
/// in smaller parts (see `AppState::synthesize_meeting_notes_async`).
pub const TOO_LONG: &str = "o trecho é maior do que o modelo consegue ler de uma vez";
/// Said when the model stopped at the length limit, so what it wrote is not the whole answer.
pub const CUT_SHORT: &str = "a resposta foi cortada pelo limite de texto";

/// Whether a failure asks for the same work in smaller pieces.
pub fn wants_smaller_parts(reason: &str) -> bool {
    reason.contains(TOO_LONG) || reason.contains(CUT_SHORT)
}

/// Set to stop the notes being written now (the user asked); read between requests and while one
/// is waiting. Cleared when a new synthesis begins.
pub fn notes_cancelled() -> &'static std::sync::atomic::AtomicBool {
    static FLAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    &FLAG
}

/// Whether something answers at a local AI address (Ollama, LM Studio): a quick connection, no
/// request. Remembered for a few seconds, since it is asked every time the AI setup is read.
pub fn endpoint_answers(raw_url: &str) -> bool {
    static SEEN: OnceLock<Mutex<Option<(String, Instant, bool)>>> = OnceLock::new();
    let seen = SEEN.get_or_init(Default::default);
    if let Some((url, at, ok)) = lock(seen).as_ref() {
        if url == raw_url && at.elapsed() < Duration::from_secs(20) {
            return *ok;
        }
    }
    let ok = url::Url::parse(raw_url.trim())
        .ok()
        .and_then(|u| u.socket_addrs(|| None).ok())
        .is_some_and(|addrs| {
            addrs
                .iter()
                .any(|a| std::net::TcpStream::connect_timeout(a, Duration::from_millis(250)).is_ok())
        });
    *lock(seen) = Some((raw_url.to_string(), Instant::now(), ok));
    ok
}

/// What a failed request's body says, in words fit to show.
fn failure_reason(status: u16, body: &str) -> String {
    let said = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
        .unwrap_or_else(|| body.trim().to_string());
    let low = said.to_lowercase();
    if low.contains("context") || low.contains("too large") || low.contains("exceed") {
        return TOO_LONG.to_string();
    }
    let short: String = said.chars().take(160).collect();
    if short.is_empty() {
        format!("IA local HTTP {status}")
    } else {
        format!("IA local HTTP {status}: {short}")
    }
}

/// How far the answer being written is, for a computer that takes minutes over it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    /// Tokens of the request read, out of the total.
    pub read: u64,
    pub to_read: u64,
    /// Words written so far.
    pub words: u64,
}

fn progress_cell() -> &'static Mutex<Progress> {
    static NOW: OnceLock<Mutex<Progress>> = OnceLock::new();
    NOW.get_or_init(Default::default)
}

impl Progress {
    /// "leu 40%", then "120 palavras". Nothing before the first sign of life.
    fn text(self) -> Option<String> {
        if self.words > 0 {
            return (self.words >= 10).then(|| format!("{} palavras", self.words / 10 * 10));
        }
        (self.to_read > 0).then(|| format!("leu {}%", (self.read * 100 / self.to_read).min(100)))
    }
}

pub fn progress_text() -> Option<String> {
    lock(progress_cell()).text()
}

/// How long the server may go without a sign of life. It tells how much it has read after every
/// 2048 tokens, so even a slow processor speaks up well before this; the whole answer has no
/// limit, since its length does.
const SILENCE: Duration = Duration::from_secs(10 * 60);

/// What came in a streamed answer so far.
#[derive(Default)]
struct Answer {
    text: String,
    /// The answer is data for the app (JSON), so its words say nothing to the user.
    data: bool,
    cut: bool,
    tok_s: f64,
}

impl Answer {
    /// One `data:` line of the stream.
    fn take(&mut self, line: &str) -> anyhow::Result<()> {
        let Some(data) = line.strip_prefix("data:").map(str::trim).filter(|d| *d != "[DONE]") else { return Ok(()) };
        let v: serde_json::Value = serde_json::from_str(data)?;
        if v.get("error").is_some() {
            anyhow::bail!(failure_reason(500, data));
        }
        if let Some(p) = v.get("prompt_progress") {
            let mut now = lock(progress_cell());
            now.read = p["processed"].as_u64().unwrap_or(0);
            now.to_read = p["total"].as_u64().unwrap_or(0);
        }
        if let Some(piece) = v["choices"][0]["delta"]["content"].as_str().filter(|p| !p.is_empty()) {
            self.text.push_str(piece);
            if !self.data {
                lock(progress_cell()).words += piece.chars().filter(|c| c.is_whitespace()).count() as u64;
            }
        }
        if let Some(why) = v["choices"][0]["finish_reason"].as_str() {
            self.cut = why == "length";
        }
        if let Some(t) = v["timings"]["predicted_per_second"].as_f64() {
            self.tok_s = t;
        }
        Ok(())
    }
}

/// One request to the built-in AI: the text, and whether it stopped at the length limit. If the
/// graphics card takes the server down with it, the request is made again on the processor.
async fn request(b: &Builtin, system: &str, user: &str, max_tokens: u32, json: bool) -> anyhow::Result<(String, bool)> {
    let _lease = Lease::take();
    let mut body = serde_json::json!({
        "max_tokens": max_tokens,
        "temperature": 0.2,
        "chat_template_kwargs": { "enable_thinking": false },
        "stream": true,
        "return_progress": true,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ]
    });
    if json {
        body["response_format"] = serde_json::json!({ "type": "json_object" });
    }
    loop {
        let port = ensure(b).await?;
        let err = match answer(port, &body).await {
            Ok(done) => return Ok(done),
            Err(err) => err,
        };
        match closed_while_answering().await {
            None => return Err(err),
            Some(RunsOn::Card) => {
                tracing::warn!(error = %err, "local AI: the server closed while using the graphics card; redoing on the processor");
            }
            Some(RunsOn::Processor) => {
                anyhow::bail!("o servidor de IA local fechou no meio da resposta; pode ter faltado memória");
            }
        }
    }
}

async fn answer(port: u16, body: &serde_json::Value) -> anyhow::Result<(String, bool)> {
    *lock(progress_cell()) = Progress::default();
    let client = reqwest::Client::builder().read_timeout(SILENCE).build()?;
    let started = Instant::now();
    let slow = |e: reqwest::Error| if e.is_timeout() { anyhow::anyhow!("a IA local demorou demais") } else { e.into() };
    let mut resp = client
        .post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
        .json(body)
        .send()
        .await
        .map_err(slow)?;
    let status = resp.status();
    if !status.is_success() {
        let said = resp.text().await.unwrap_or_default();
        tracing::warn!(status = status.as_u16(), body = %said.chars().take(400).collect::<String>(), "local AI: request refused");
        anyhow::bail!(failure_reason(status.as_u16(), &said));
    }
    let mut got = Answer { data: body.get("response_format").is_some(), ..Default::default() };
    // Bytes, not text: a chunk can end in the middle of an accented letter.
    let mut pending: Vec<u8> = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(slow)? {
        pending.extend_from_slice(&chunk);
        while let Some(end) = pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            got.take(String::from_utf8_lossy(&line).trim())?;
        }
    }
    tracing::info!(
        secs = started.elapsed().as_secs(),
        words = lock(progress_cell()).words,
        tok_s = got.tok_s,
        cut = got.cut,
        "local AI: answered"
    );
    let text = strip_thinking(&got.text);
    anyhow::ensure!(!text.is_empty(), "Resposta vazia da IA local");
    Ok((text, got.cut))
}

/// One request to the built-in AI. `json` asks for a JSON object back. An answer that stopped at
/// the length limit is a failure (`CUT_SHORT`): half an ata must not pass for a whole one.
pub async fn complete(b: &Builtin, system: &str, user: &str, max_tokens: u32, json: bool) -> anyhow::Result<String> {
    let (text, cut) = request(b, system, user, max_tokens, json).await?;
    anyhow::ensure!(!cut, CUT_SHORT);
    Ok(text)
}

/// "Testar" for the built-in AI: opens the model and asks for one word.
pub async fn self_test(b: &Builtin) -> anyhow::Result<()> {
    request(b, "Responda com uma palavra.", "Diga: ok", 8, false).await.map(|_| ())
}

fn strip_thinking(text: &str) -> String {
    let mut out = text.to_string();
    while let (Some(a), Some(b)) = (out.find("<think>"), out.find("</think>")) {
        if b < a {
            break;
        }
        out.replace_range(a..b + "</think>".len(), "");
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_request_says_why() {
        let body = r#"{"error":{"code":400,"message":"the request exceeds the available context size, try increasing it"}}"#;
        assert_eq!(failure_reason(400, body), TOO_LONG);
        assert!(wants_smaller_parts(&format!("IA do Entrelinhas: {TOO_LONG}")));
        assert_eq!(failure_reason(500, ""), "IA local HTTP 500");
        assert_eq!(failure_reason(500, r#"{"error":{"message":"out of memory"}}"#), "IA local HTTP 500: out of memory");
    }

    #[test]
    fn nothing_listening_means_the_address_does_not_answer() {
        assert!(!endpoint_answers("http://127.0.0.1:9/v1"));
        assert!(!endpoint_answers("isto não é um endereço"));
    }

    #[test]
    fn the_recommendation_follows_memory() {
        assert_eq!(recommended(32, Graphics::Strong).id, "12b");
        assert_eq!(recommended(24, Graphics::Strong).id, "12b");
        assert_eq!(recommended(16, Graphics::Strong).id, "e4b");
        assert_eq!(recommended(8, Graphics::Strong).id, "e4b");
    }

    #[test]
    fn without_a_strong_card_the_light_model_is_recommended() {
        assert_eq!(recommended(64, Graphics::Modest).id, "e4b");
        assert_eq!(recommended(64, Graphics::None).id, "e4b");
    }

    #[test]
    fn the_graphics_are_told_from_the_servers_list() {
        let list = |card: &str| graphics_in(&format!("Available devices:\n  Vulkan0: {card}\n"));
        assert_eq!(list("Intel(R) Arc(TM) 140V GPU (16GB) (18376 MiB, 17608 MiB free)"), Graphics::Strong);
        assert_eq!(list("NVIDIA GeForce RTX 3060 (12288 MiB, 11500 MiB free)"), Graphics::Strong);
        assert_eq!(list("NVIDIA GeForce GTX 1650 (4096 MiB, 3500 MiB free)"), Graphics::Modest);
        assert_eq!(list("Intel(R) UHD Graphics 620 (16268 MiB, 15000 MiB free)"), Graphics::Modest);
        assert_eq!(list("AMD Radeon(TM) Graphics (16268 MiB, 15000 MiB free)"), Graphics::Modest);
        assert_eq!(list("llvmpipe (LLVM 17) (16268 MiB, 15000 MiB free)"), Graphics::None);
        assert_eq!(graphics_in("Available devices:\n"), Graphics::None);
        let two = "  Vulkan0: Intel(R) UHD Graphics 770 (16268 MiB, 15000 MiB free)\n  Vulkan1: NVIDIA GeForce RTX 4070 (12282 MiB, 11000 MiB free)";
        assert_eq!(graphics_in(two), Graphics::Strong);
    }

    #[test]
    fn a_streamed_answer_is_put_together() {
        let mut a = Answer::default();
        for line in [
            r#"data: {"choices":[{"delta":{"role":"assistant","content":null},"finish_reason":null}],"prompt_progress":{"total":4000,"cache":0,"processed":2048,"time_ms":900}}"#,
            "",
            r#"data: {"choices":[{"delta":{"content":"Olá"},"finish_reason":null}]}"#,
            r#"data: {"choices":[{"delta":{"content":", time"},"finish_reason":null}]}"#,
            r#"data: {"choices":[{"delta":{},"finish_reason":"length"}],"timings":{"predicted_per_second":7.5}}"#,
            "data: [DONE]",
        ] {
            a.take(line).unwrap();
        }
        assert_eq!((a.text.as_str(), a.cut, a.tok_s), ("Olá, time", true, 7.5));
        let err = a.take(r#"data: {"error":{"code":400,"message":"the context is too large"}}"#).unwrap_err();
        assert_eq!(err.to_string(), TOO_LONG);
    }

    #[test]
    fn a_slow_answer_tells_how_far_it_is() {
        let at = |read, to_read, words| Progress { read, to_read, words }.text();
        assert_eq!(at(0, 0, 0), None);
        assert_eq!(at(4096, 16_384, 0).as_deref(), Some("leu 25%"));
        assert_eq!(at(16_384, 16_384, 4), None);
        assert_eq!(at(16_384, 16_384, 128).as_deref(), Some("120 palavras"));
    }

    #[test]
    fn a_server_that_ran_out_of_memory_says_so() {
        assert!(closed_reason("ggml_backend_cpu_buffer_type_alloc_buffer: failed to allocate buffer of size 5").contains("memória livre"));
        assert!(!closed_reason("unknown model architecture").contains("memória"));
    }

    #[test]
    fn thinking_is_dropped() {
        assert_eq!(strip_thinking("<think>hmm</think>\n\nOi"), "Oi");
        assert_eq!(strip_thinking("Oi"), "Oi");
    }
}
