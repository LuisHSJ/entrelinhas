//! Starting and stopping the live subtitles from the app (tray, settings, the bar itself), and
//! what the subtitle bar and the settings page are told.

use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::{Result, bail};
use serde_json::{Value, json};
use tracing::info;

use super::draft::DraftTranslator;
use super::{CaptionEngine, CaptionEvent, CaptionFlow, CaptionSession, DraftSetup, LiveSentence, SonioxConfig, models};
use crate::meetings::recorder::MeetingUtterance;
use crate::models::downloader::DownloadCancelToken;
use crate::app_state::{AppState, HostEvent};
use crate::settings::{SECRET_SONIOX_API_KEY, key_hint};

/// Translate everything into Brazilian Portuguese; English and Spanish are what is usually heard.
const TARGET: &str = "pt";
const HINTS: [&str; 3] = ["en", "es", "pt"];

#[derive(Default)]
pub struct CaptionsRuntime {
    pub session: Option<CaptionSession>,
    pub error: Option<String>,
    pub device: Option<String>,
    pub flow: CaptionFlow,
    pub visible: bool,
    /// Shared by every session: the draft models stay loaded while the subtitles run.
    pub translator: Option<Arc<DraftTranslator>>,
    /// The draft models being installed: bytes done and total.
    pub installing: Option<(u64, u64)>,
    pub install_error: Option<String>,
    /// The language the subtitles last heard (not Portuguese): what the room speaks.
    pub room_lang: Option<String>,
    /// No sound for a while: the stream is closed (Soniox isn't charging) until sound comes back.
    pub paused: bool,
    /// The last translated sentence put in the recording meeting (its start in the subtitles,
    /// and where it went in the meeting), so an amended one replaces it.
    meeting_line: Option<(f64, f64)>,
}

/// Who the subtitles' translation is in a meeting's transcript.
pub const MEETING_SPEAKER: &str = "Legenda (português)";

fn lock(m: &Mutex<CaptionsRuntime>) -> MutexGuard<'_, CaptionsRuntime> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Dev: a key saved in this app's real vault (whatever ENTRELINHAS_DATA_DIR says), for the
/// ignored tests that go through the real services.
#[cfg(test)]
pub(crate) fn saved_key(secret: &str) -> Option<String> {
    let paths = crate::paths::AppPaths::resolve_with(|k| if k == crate::paths::ENV_DATA_DIR { None } else { std::env::var_os(k) }).ok()?;
    crate::settings::SettingsManager::load(paths).ok()?.get_secret(secret).ok().flatten()
}

impl AppState {
    /// The Soniox key, while the cloud may be used: None in the 100% local mode, which is what
    /// keeps the subtitles, the interpretation and the live meetings from opening a stream.
    pub(crate) fn soniox_key(&self) -> Option<String> {
        if self.settings.snapshot().cloud_blocked() {
            return None;
        }
        self.saved_soniox_key()
    }

    fn saved_soniox_key(&self) -> Option<String> {
        self.settings
            .get_secret(SECRET_SONIOX_API_KEY)
            .ok()
            .flatten()
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty())
    }

    /// Whether the subtitles are (or would be) made on this computer: always without a key or in
    /// the 100% local mode, else as chosen.
    fn captions_stay_here(&self) -> bool {
        self.settings.snapshot().captions_local || self.soniox_key().is_none()
    }

    /// The model that hears each phrase of the local subtitles again: the default one when it is
    /// here (the quickest for its accuracy), else the one the user dictates with.
    fn second_hearing(&self) -> Option<String> {
        use crate::models::catalog::{DEFAULT_DICTATION_MODEL_ID, is_dictation_model_downloaded};
        [DEFAULT_DICTATION_MODEL_ID.to_string(), self.settings.snapshot().selected_model_id]
            .into_iter()
            .find(|id| is_dictation_model_downloaded(&self.paths.models_dir, id))
    }

    /// What Configurações › Ao vivo › Legendas shows.
    pub fn captions_status(&self) -> Value {
        let key = self.saved_soniox_key();
        let settings = self.settings.snapshot();
        let installed = models::installed(&self.paths.models_dir);
        let second_hearing = self.second_hearing().is_some();
        let stay_here = self.captions_stay_here();
        let rt = lock(&self.captions);
        let local = rt.session.as_ref().map_or(stay_here, |s| s.local);
        json!({
            "running": rt.session.is_some(),
            "blocked": settings.cloud_blocked(),
            "engine": if local { "local" } else { "soniox" },
            "secondHearing": second_hearing,
            "hasKey": key.is_some(),
            "keyHint": key.as_deref().and_then(key_hint),
            "error": rt.error,
            "paused": rt.paused,
            "device": rt.device,
            "textSize": settings.captions_text_size,
            "draft": settings.captions_draft,
            "meetingsLive": settings.meetings_live_soniox,
            "draftModels": {
                "installed": installed,
                "megabytes": models::total_bytes() / 1_000_000,
                "progress": rt.installing.map(|(done, total)| done as f64 / total.max(1) as f64),
                "error": rt.install_error,
            },
        })
    }

    fn captions_bar(&self, rt: &CaptionsRuntime) -> Value {
        json!({
            "running": rt.session.is_some(),
            "flow": rt.flow,
            "error": rt.error,
            "paused": rt.paused,
            "textSize": self.settings.snapshot().captions_text_size,
        })
    }

    pub(crate) fn captions_changed(&self) {
        let bar = {
            let rt = lock(&self.captions);
            self.captions_bar(&rt)
        };
        self.emit_host(HostEvent::CaptionsUpdate(bar));
        self.push("captions.changed", self.captions_status());
        self.emit_host(HostEvent::RefreshTrayMenu);
    }

    pub fn captions_running(&self) -> bool {
        lock(&self.captions).session.is_some()
    }

    pub fn start_captions(self: &Arc<Self>) -> Result<()> {
        if self.captions_running() {
            return Ok(());
        }
        let installed = models::installed(&self.paths.models_dir);
        let root = models::root(&self.paths.models_dir);
        let stay_here = self.captions_stay_here();
        let engine = match self.soniox_key().filter(|_| !stay_here) {
            Some(key) => CaptionEngine::Soniox(SonioxConfig {
                key,
                target: Some(TARGET.into()),
                hints: HINTS.iter().map(|s| s.to_string()).collect(),
                speakers: false,
            }),
            None if lock(&self.captions).installing.is_some() => {
                bail!("Os modelos das legendas ainda estão baixando. Espere terminar e ligue de novo.");
            }
            None if !installed => {
                bail!("Faltam os modelos das legendas (1,5 GB). Baixe em Configurações › Ao vivo.");
            }
            None => CaptionEngine::Local {
                hearing: root.join("hearing"),
                // An engine of its own: the app's holds one model at a time, and meetings and
                // dictation would keep taking it back.
                again: self
                    .second_hearing()
                    .map(|id| (crate::models::stt::LocalSttEngine::new(self.paths.models_dir.clone()), id)),
            },
        };
        let weak = Arc::downgrade(self);
        let sink: super::CaptionSink = Arc::new(move |id, event| {
            if let Some(state) = weak.upgrade() {
                state.on_caption_event(id, event);
            }
        });
        let draft = {
            let mut rt = lock(&self.captions);
            let translator = rt
                .translator
                .get_or_insert_with(|| Arc::new(DraftTranslator::new(root.clone())))
                .clone();
            DraftSetup {
                enabled: self.settings.snapshot().captions_draft,
                translator,
                hearing: (installed && rt.installing.is_none()).then(|| root.join("hearing")),
            }
        };
        let session = match CaptionSession::start(&self.tokio_rt, engine, draft, sink) {
            Ok(s) => s,
            Err(e) => {
                lock(&self.captions).error = Some(e.to_string());
                self.captions_changed();
                return Err(e);
            }
        };
        {
            let mut rt = lock(&self.captions);
            rt.device = Some(session.device.clone());
            rt.session = Some(session);
            rt.error = None;
            rt.paused = false;
            rt.meeting_line = None;
            rt.flow = CaptionFlow::default();
            rt.visible = true;
        }
        self.emit_host(HostEvent::CaptionsVisible(true));
        self.captions_changed();
        Ok(())
    }

    /// Stops listening and hides the bar.
    pub fn stop_captions(&self) {
        let session = {
            let mut rt = lock(&self.captions);
            rt.visible = false;
            rt.error = None;
            rt.paused = false;
            rt.session.take()
        };
        if let Some(mut s) = session {
            info!(session = s.id, "captions: stopped");
            s.stop();
        }
        self.unload_draft_models();
        self.emit_host(HostEvent::CaptionsVisible(false));
        self.captions_changed();
    }

    /// Starts or stops; true when now running.
    pub fn toggle_captions(self: &Arc<Self>) -> Result<bool> {
        if self.captions_running() {
            self.stop_captions();
            Ok(false)
        } else {
            self.start_captions()?;
            Ok(true)
        }
    }

    pub fn set_captions_text_size(&self, size: u32) -> Result<()> {
        self.settings.update(|s| s.captions_text_size = size.clamp(12, 40))?;
        self.captions_changed();
        Ok(())
    }

    /// The 100% local mode went on or off: a session in the cloud ends, one on this computer
    /// goes on.
    pub fn captions_cloud_changed(&self) {
        let in_the_cloud = lock(&self.captions).session.as_ref().is_some_and(|s| !s.local);
        if in_the_cloud && self.settings.snapshot().cloud_blocked() {
            self.stop_captions();
        } else {
            self.captions_changed();
        }
    }

    /// Soniox or this computer, for whoever has the key; a running session restarts to take it.
    pub fn set_captions_engine(self: &Arc<Self>, local: bool) -> Result<()> {
        if local && !models::installed(&self.paths.models_dir) {
            bail!("Baixe antes os modelos das legendas.");
        }
        self.settings.update(|s| s.captions_local = local)?;
        let running = lock(&self.captions).session.as_ref().map(|s| s.local);
        if running.is_some_and(|now| now != self.captions_stay_here()) {
            self.stop_captions();
            self.start_captions()?;
        }
        self.captions_changed();
        Ok(())
    }

    /// The draft models take 1 GB and more while loaded: they go when the subtitles stop.
    fn unload_draft_models(&self) {
        let translator = lock(&self.captions).translator.clone();
        if let Some(t) = translator {
            t.unload();
        }
    }

    /// Turns the draft on or off; a running session restarts to take it.
    pub fn set_meetings_live(&self, on: bool) -> Result<()> {
        self.settings.update(|s| s.meetings_live_soniox = on)?;
        Ok(())
    }

    pub fn set_captions_draft(self: &Arc<Self>, on: bool) -> Result<()> {
        self.settings.update(|s| s.captions_draft = on)?;
        if self.captions_running() {
            self.stop_captions();
            self.start_captions()?;
        }
        self.captions_changed();
        Ok(())
    }

    /// Fetches the draft models, in the background.
    pub fn install_draft_models(self: &Arc<Self>) -> Result<()> {
        {
            let mut rt = lock(&self.captions);
            if rt.installing.is_some() {
                return Ok(());
            }
            rt.installing = Some((0, models::total_bytes()));
            rt.install_error = None;
        }
        self.captions_changed();
        let me = Arc::clone(self);
        self.tokio_rt.spawn(async move {
            let last = Arc::new(Mutex::new(std::time::Instant::now()));
            let weak = Arc::downgrade(&me);
            let progress: Arc<dyn Fn(u64, u64) + Send + Sync> = Arc::new(move |done, total| {
                let Some(state) = weak.upgrade() else { return };
                lock(&state.captions).installing = Some((done, total));
                let mut at = last.lock().unwrap_or_else(|e| e.into_inner());
                if at.elapsed().as_millis() >= 250 || done >= total {
                    *at = std::time::Instant::now();
                    state.push("captions.changed", state.captions_status());
                }
            });
            let result = models::install(&me.downloader, &me.paths.models_dir, DownloadCancelToken::new(), progress).await;
            {
                let mut rt = lock(&me.captions);
                rt.installing = None;
                rt.install_error = result.err().map(|e| e.to_string());
            }
            info!(ok = lock(&me.captions).install_error.is_none(), "captions: draft models installed");
            me.captions_changed();
        });
        Ok(())
    }

    pub fn remove_draft_models(self: &Arc<Self>) -> Result<()> {
        if lock(&self.captions).installing.is_some() {
            bail!("Espere o download terminar.");
        }
        let running = self.captions_running();
        if running {
            self.stop_captions();
        }
        lock(&self.captions).translator = None;
        // A session that just ended may still be closing its files.
        let mut tries = 0;
        while let Err(e) = models::remove(&self.paths.models_dir) {
            tries += 1;
            if !running || tries > 12 {
                bail!("Não foi possível apagar os modelos: {e}");
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        // The choice of this computer goes with them, for whoever has the other.
        self.settings.update(|s| s.captions_local = false)?;
        if running && !self.captions_stay_here() {
            self.start_captions()?;
        }
        self.captions_changed();
        Ok(())
    }

    pub fn save_captions_bar_width(&self, width: u32) {
        let _ = self.settings.update(|s| s.captions_width = Some(width));
    }

    pub fn set_soniox_key(&self, key: &str) -> Result<()> {
        let key = key.trim();
        if key.is_empty() {
            bail!("Cole a chave do Soniox.");
        }
        self.settings.set_secret(SECRET_SONIOX_API_KEY, key)?;
        self.captions_changed();
        Ok(())
    }

    pub fn clear_soniox_key(&self) -> Result<()> {
        if lock(&self.captions).session.as_ref().is_some_and(|s| !s.local) {
            self.stop_captions();
        }
        self.settings.delete_secret(SECRET_SONIOX_API_KEY)?;
        self.captions_changed();
        Ok(())
    }

    /// While a meeting records, the subtitles' translation goes in its transcript, where it was
    /// said (what was said itself the meeting already transcribes).
    fn captions_into_meeting(&self, rt: &mut CaptionsRuntime, began: std::time::Instant, done: &[LiveSentence]) {
        let Ok(mut m) = self.meeting.lock() else { return };
        if !m.is_recording() {
            return;
        }
        for s in done {
            let Some(text) = s.translation.as_deref().map(str::trim).filter(|t| !t.is_empty()) else { continue };
            let amended = rt.meeting_line.filter(|(start, _)| *start == s.start).map(|(_, at)| at);
            if let Some(at) = amended {
                let last = m.utterances.iter_mut().rev().find(|u| u.source == "captions" && u.offset_seconds == at);
                if let Some(u) = last {
                    u.text = text.to_string();
                    continue;
                }
            }
            let ago = (began.elapsed().as_secs_f64() - s.start).max(0.0);
            let at = (m.active_seconds() - ago).max(0.0);
            m.utterances.push(MeetingUtterance {
                speaker: MEETING_SPEAKER.into(),
                text: text.to_string(),
                offset_seconds: at,
                source: "captions".into(),
            });
            rt.meeting_line = Some((s.start, at));
        }
    }

    fn on_caption_event(&self, id: u64, event: CaptionEvent) {
        match event {
            CaptionEvent::Flow(flow) => {
                let bar = {
                    let mut rt = lock(&self.captions);
                    if rt.session.as_ref().map(|s| s.id) != Some(id) {
                        return;
                    }
                    rt.flow = flow;
                    self.captions_bar(&rt)
                };
                self.emit_host(HostEvent::CaptionsUpdate(bar));
            }
            CaptionEvent::Sentences(done) => {
                // A few words in a language that isn't mine: the room's language, for the interpreter.
                let heard = done.iter().rev().find_map(|s| {
                    let lang = s.lang.as_deref()?;
                    (lang != TARGET && s.original.split_whitespace().count() >= 3).then(|| lang.to_string())
                });
                let mut rt = lock(&self.captions);
                let Some(began) = rt.session.as_ref().filter(|s| s.id == id).map(|s| s.began) else { return };
                if let Some(lang) = heard {
                    rt.room_lang = Some(lang);
                }
                self.captions_into_meeting(&mut rt, began, &done);
            }
            CaptionEvent::Paused(paused) => {
                {
                    let mut rt = lock(&self.captions);
                    if rt.session.as_ref().map(|s| s.id) != Some(id) {
                        return;
                    }
                    rt.paused = paused;
                }
                self.captions_changed();
            }
            CaptionEvent::Ended(error) => {
                let session = {
                    let mut rt = lock(&self.captions);
                    if rt.session.as_ref().map(|s| s.id) != Some(id) {
                        return;
                    }
                    rt.error = error.or_else(|| Some("As legendas pararam.".into()));
                    rt.paused = false;
                    rt.session.take()
                };
                // The stream broke: stop the audio too (outside the lock: the draft reports
                // through it), and say why in the bar.
                if let Some(mut s) = session {
                    s.stop();
                }
                self.unload_draft_models();
                self.captions_changed();
            }
        }
    }
}
