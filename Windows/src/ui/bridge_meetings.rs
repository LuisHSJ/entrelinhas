use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use chrono::Utc;
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::app_state::{play_wav_file_background, AppState, HostEvent, Surface};
use crate::db::{ActionItem, WebhookDeliveryDTO};
use crate::meetings::export::{self, ExportOptions};
use crate::meetings::{
    detect_running_meeting, parse_transcript_markdown, CompanionMode,
    MeetingSummaryStyle, SectionKind, SectionSpec,
};
use crate::organization::{add_to_folder, create_folder, ensure_built_in_folders};
use crate::settings::SECRET_MEETING_WEBHOOK;
use crate::ui::bridge::{opt_bool, opt_str, req_str, BridgeError};
use crate::ui::pdf::PdfRequest;
use crate::win32::shell::{
    open_url, open_windows_calendar_settings, pick_open_files, reveal_in_explorer, FileDialogFilter,
};

pub async fn handle(
    state: Arc<AppState>,
    _surface: Surface,
    method: &str,
    params: &Map<String, Value>,
) -> Result<Value, BridgeError> {
    match method {
        "companion.mode" => {
            let mode = req_str(params, "mode")?;
            if mode == "open-main" {
                let (is_active, meeting_id) = state
                    .meeting
                    .lock()
                    .map(|m| {
                        (
                            m.is_active_or_starting(),
                            m.session_id.clone().or_else(|| m.saved_meeting_id.clone()),
                        )
                    })
                    .unwrap_or((false, None));
                let collapsed = if is_active { "dock" } else { "closed" };
                if let Ok(mut c) = state.companion.lock() {
                    c.set_mode(collapsed);
                }
                state.emit_host(HostEvent::SetCompanionMode(collapsed.to_string()));
                if collapsed != "closed" {
                    state.push_to(
                        Surface::Companion,
                        "companion.mode",
                        json!({ "mode": collapsed }),
                    );
                }
                let route = match meeting_id {
                    Some(id) => json!({ "screen": "meetings", "itemId": id }),
                    None => json!({ "screen": "meetings" }),
                };
                state.emit_host(HostEvent::ShowMain { route: Some(route) });
                return Ok(json!({ "ok": true }));
            }
            let is_active_capture = state
                .meeting
                .lock()
                .map(|m| m.is_active_or_starting())
                .unwrap_or(false);
            let s = state.settings.snapshot();
            let normalized = if mode == "close" {
                if is_active_capture && s.meeting_indicator_style == "screenEdge" {
                    "dock".to_string()
                } else {
                    "closed".to_string()
                }
            } else if mode == "dock" || mode == "dock-open" || mode == "dockOpen" {
                // With the meeting bar there is no floating pill to fold into: the panel closes.
                if s.meeting_indicator_style == "screenEdge" {
                    "dock".to_string()
                } else {
                    "closed".to_string()
                }
            } else {
                mode.clone()
            };
            if let Ok(mut c) = state.companion.lock() {
                c.set_mode(&normalized);
            }
            state.emit_host(HostEvent::SetCompanionMode(normalized.clone()));
            if normalized != "closed" {
                state.push_to(
                    Surface::Companion,
                    "companion.mode",
                    json!({ "mode": normalized }),
                );
            }
            Ok(json!({ "ok": true }))
        }
        "meetings.today" => {
            let mut today = state.meetings_today_dto();
            if today.get("live").is_some_and(|v| v.is_object()) {
                let (eid, elabel) = state.live_ai_engine_summary().await;
                if let Some(obj) = today.get_mut("live").and_then(Value::as_object_mut) {
                    obj.insert("aiEngineId".to_string(), json!(eid));
                    obj.insert("aiEngineLabel".to_string(), json!(elabel));
                }
            }
            Ok(today)
        }
        "meetings.record" => {
            let event_id = opt_str(params, "eventId");
            let st = Arc::clone(&state);
            let res = tokio::task::spawn_blocking(move || st.start_meeting(event_id.as_deref(), false))
                .await
                .map_err(|e| BridgeError::new(e.to_string()))?
                .map_err(|e| BridgeError::new(e.to_string()))?;
            Ok(res)
        }
        "meetings.joinAndRecord" => {
            let event_id = opt_str(params, "eventId");
            if let Some(ref eid) = event_id {
                if let Some(url) = state
                    .calendar
                    .todays_events()
                    .into_iter()
                    .find(|e| e.id == *eid)
                    .and_then(|e| e.url)
                {
                    let _ = open_url(&url);
                }
            } else if let Some(det) = detect_running_meeting().and_then(|d| d.conferencing_url) {
                let _ = open_url(&det);
            }
            let st = Arc::clone(&state);
            let res = tokio::task::spawn_blocking(move || st.start_meeting(event_id.as_deref(), false))
                .await
                .map_err(|e| BridgeError::new(e.to_string()))?
                .map_err(|e| BridgeError::new(e.to_string()))?;
            Ok(res)
        }
        "meetings.continue" => Err(BridgeError::new(
            "Ainda não é possível continuar a gravação de uma reunião no Windows.",
        )),
        "meetings.stop" => {
            let st = Arc::clone(&state);
            let res = tokio::task::spawn_blocking(move || st.stop_meeting())
                .await
                .map_err(|e| BridgeError::new(e.to_string()))?
                .map_err(|e| BridgeError::new(e.to_string()))?;
            Ok(res)
        }
        "meetings.export" => {
            let id = req_str(params, "id")?;
            let format = opt_str(params, "format").unwrap_or_default();
            let meeting = state
                .store
                .get_meeting(&id)?
                .ok_or_else(|| BridgeError::new("Reunião não encontrada."))?;
            let s = state.settings.snapshot();
            let own_emails: Vec<String> = s.user_email.iter().chain(&meeting.calendar_account).cloned().collect();
            let options = ExportOptions {
                transcript: opt_bool(params, "transcript").unwrap_or(false),
                notes: opt_bool(params, "notes").unwrap_or(false),
                user_name: s
                    .user_display_name
                    .clone()
                    .or_else(|| export::name_among_guests(&meeting, &own_emails))
                    .or(s.email_signoff_name),
            };
            let doc = export::Document::new(&meeting, &options);
            if doc.is_empty() {
                return Err(BridgeError::new(
                    "Esta reunião ainda não tem ata. Para exportar o que foi dito, marque “Incluir transcrição”.",
                ));
            }
            // To print on paper: the page itself, no file.
            if format == "html" {
                return Ok(json!({ "ok": true, "html": export::html::render(&doc) }));
            }
            let (ext, name) = match format.as_str() {
                "pdf" => ("pdf", "Documento PDF (*.pdf)"),
                "docx" => ("docx", "Documento do Word (*.docx)"),
                _ => ("md", "Markdown (*.md)"),
            };
            let Some(path) = crate::win32::shell::pick_save_file(
                0,
                "Exportar reunião",
                &format!("{}.{ext}", export::file_stem(&meeting)),
                Some(ext),
                &[crate::win32::shell::FileDialogFilter { name: name.to_string(), spec: format!("*.{ext}") }],
            )
            .unwrap_or(None) else {
                return Ok(json!({ "ok": false, "cancelled": true, "path": null }));
            };
            let failed = |e: String| BridgeError::new(format!("Não foi possível salvar o arquivo: {e}"));
            if ext == "pdf" {
                let (done, answer) = std::sync::mpsc::channel();
                let html = export::html::render(&doc);
                state.emit_host(HostEvent::SavePdf(PdfRequest { html, path: path.clone(), done }));
                tokio::task::spawn_blocking(move || answer.recv_timeout(std::time::Duration::from_secs(60)))
                    .await
                    .map_err(|e| failed(e.to_string()))?
                    .map_err(|_| failed("o PDF demorou demais para ficar pronto".into()))?
                    .map_err(failed)?;
            } else {
                let bytes = if ext == "docx" {
                    export::docx::render(&doc).map_err(|e| failed(e.to_string()))?
                } else {
                    export::render_markdown(&doc).into_bytes()
                };
                std::fs::write(&path, bytes).map_err(|e| failed(e.to_string()))?;
            }
            let _ = reveal_in_explorer(&path);
            Ok(json!({ "ok": true, "path": path.to_string_lossy() }))
        }
        "meetings.cancelNotes" => {
            crate::ai::local::notes_cancelled().store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(json!({ "ok": true }))
        }
        "meetings.dismiss" => {
            let mut close_companion = false;
            if let Ok(mut m) = state.meeting.lock() {
                if m.phase == Some(crate::meetings::MeetingPhase::Error) {
                    // Thrown away by the user: nothing to recover at the next launch.
                    if let Some(id) = m.pending_retry.as_ref().map(|r| r.session_id.clone()) {
                        crate::meetings::scratch::remove(&state.paths.audio_dir, &id);
                    }
                    m.clear_error();
                } else if m.phase == Some(crate::meetings::MeetingPhase::Saved) {
                    m.reset_to_idle();
                    close_companion = true;
                }
            }
            if let Some(det) = detect_running_meeting() {
                if let Ok(mut d) = state.dismissed_meeting_keys.lock() {
                    if !d.contains(&det.app_name) {
                        d.push(det.app_name);
                    }
                }
            }
            let close_detect = state
                .companion
                .lock()
                .map(|mut c| {
                    if c.mode == CompanionMode::Detect || close_companion {
                        c.set_mode("closed");
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if close_detect {
                state.emit_host(HostEvent::SetCompanionMode("closed".to_string()));
            }
            state.push("meeting.changed", Value::Null);
            Ok(state.meetings_today_dto())
        }
        "meetings.join" => {
            let event_id = req_str(params, "eventId")?;
            let url = state
                .calendar
                .todays_events()
                .into_iter()
                .find(|e| e.id == event_id)
                .and_then(|e| e.url);
            let opened = match url {
                Some(u) => open_url(&u).is_ok(),
                None => false,
            };
            Ok(json!({ "ok": opened }))
        }
        "meetings.startRoom" => {
            let event_id = opt_str(params, "eventId");
            let st = Arc::clone(&state);
            let res = tokio::task::spawn_blocking(move || st.start_meeting(event_id.as_deref(), true))
                .await
                .map_err(|e| BridgeError::new(e.to_string()))?
                .map_err(|e| BridgeError::new(e.to_string()))?;
            Ok(res)
        }
        "meetings.pause" => {
            state.toggle_meeting_pause();
            Ok(state.meetings_today_dto())
        }
        "meetings.keepRecording" => {
            let mut cleared_auto_stop_meta: Option<(String, String, i64)> = None;
            let has_retry = state
                .meeting
                .lock()
                .map(|mut m| {
                    if let Some(deadline) = m.auto_stop_at.take() {
                        let remaining = (deadline - Utc::now()).num_seconds().max(0);
                        let reason = m
                            .auto_stop_reason
                            .take()
                            .unwrap_or_else(|| "unknown".to_string());
                        let app_name = m
                            .app_name
                            .clone()
                            .unwrap_or_else(|| "unknown".to_string());
                        cleared_auto_stop_meta = Some((app_name, reason, remaining));
                        m.suppress_auto_stop = true;
                    } else {
                        m.auto_stop_reason = None;
                    }
                    m.phase == Some(crate::meetings::MeetingPhase::Error)
                        && m.pending_retry.is_some()
                })
                .unwrap_or(false);
            if let Some((app_name, reason, remaining)) = cleared_auto_stop_meta {
                let s = state.settings.snapshot();
                state.analytics.capture(
                    "meeting_auto_stop_kept",
                    crate::analytics::build_props([
                        ("app_name", json!(app_name)),
                        ("reason", json!(reason)),
                        ("smart_auto_stop_enabled", json!(s.labs_smart_auto_stop_enabled)),
                        ("seconds_remaining", json!(remaining)),
                    ]),
                );
            }
            if has_retry {
                let st = Arc::clone(&state);
                let res = tokio::task::spawn_blocking(move || st.stop_meeting())
                    .await
                    .map_err(|e| BridgeError::new(e.to_string()))?
                    .map_err(|e| BridgeError::new(e.to_string()))?;
                return Ok(res);
            }
            state.push("meeting.changed", Value::Null);
            Ok(state.meetings_today_dto())
        }
        "meetings.bookmark" => {
            let ok = if let Ok(mut m) = state.meeting.lock() {
                if m.is_recording() {
                    m.add_bookmark(opt_str(params, "label"));
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if ok {
                state.save_meeting_notes_for_recovery();
                state.push("meeting.changed", Value::Null);
            }
            Ok(json!({ "ok": ok }))
        }
        "meetings.selectMic" => {
            let uid = opt_str(params, "uid");
            state.settings.update(|s| {
                s.input_device_uid = uid.clone();
                s.follow_system_microphone = uid.is_none();
            })?;
            if let Ok(mut m) = state.meeting.lock() {
                m.mic_uid = uid;
            }
            state.push("meeting.changed", Value::Null);
            Ok(state.meetings_today_dto())
        }
        "meetings.audioSettings" => {
            state.emit_host(HostEvent::OpenSettingsAudio);
            Ok(json!({ "ok": true }))
        }
        "calendar.state" => {
            let s = state.settings.snapshot();
            let cs = state.calendar.load_state(s.meeting_use_calendar_hints);
            Ok(serde_json::to_value(cs)?)
        }
        "calendar.connect" => {
            state.settings.update(|s| {
                s.meeting_use_calendar_hints = true;
            })?;
            let cs = state.calendar.load_state(true);
            Ok(serde_json::to_value(cs)?)
        }
        "calendar.openAccounts" => {
            let _ = open_windows_calendar_settings();
            Ok(json!({ "ok": true }))
        }
        "meetings.detail" => {
            let id = req_str(params, "id")?;
            // The meeting being recorded is saved only when it stops; until then its
            // screen shows it as it stands (the side bar's "Gravando reunião" opens it).
            let live = || state.meeting.lock().ok().and_then(|m| m.live_record(&id));
            let rec = match state.store.get_meeting(&id)? {
                Some(rec) => rec,
                None => live().ok_or_else(|| BridgeError::new("Reunião não encontrada"))?,
            };
            let mut detail = rec.to_detail();
            detail.is_enhancing_notes = state
                .enhancing_meeting_ids
                .lock()
                .map(|s| s.contains(&id))
                .unwrap_or(false);
            Ok(serde_json::to_value(detail)?)
        }
        "meetings.openInCalendar" => {
            let id = req_str(params, "id")?;
            let _target = opt_str(params, "target");
            let rec = state
                .store
                .get_meeting(&id)?
                .ok_or_else(|| BridgeError::new("Reunião não encontrada"))?;
            if let Some(ref url) = rec.conferencing_url {
                let _ = open_url(url);
                return Ok(json!({ "ok": true }));
            }
            Ok(json!({ "ok": false }))
        }
        "meetings.revealFile" => {
            let id = req_str(params, "id")?;
            let md = state.paths.meeting_archive_file(&id).map_err(|e| BridgeError::new(e.to_string()))?;
            if md.exists() {
                let _ = reveal_in_explorer(&md);
                return Ok(json!({ "ok": true }));
            }
            Ok(json!({ "ok": false }))
        }
        "meetings.openAudio" => {
            let id = req_str(params, "id")?;
            let rec = state
                .store
                .get_meeting(&id)?
                .ok_or_else(|| BridgeError::new("Reunião não encontrada"))?;
            if let Some(ref path_str) = rec.audio_path {
                let p = PathBuf::from(path_str);
                if p.exists() {
                    play_wav_file_background(&p);
                    return Ok(json!({ "ok": true }));
                }
            }
            Ok(json!({ "ok": false }))
        }
        "meetings.recipes" => {
            let list = state
                .ask_template_store
                .read()
                .map(|s| s.all_templates())
                .unwrap_or_default();
            Ok(serde_json::to_value(list)?)
        }
        "meetings.saveRecipe" => {
            let id = opt_str(params, "id");
            let title = req_str(params, "title")?;
            let prompt = req_str(params, "prompt")?;
            let mut store = state
                .ask_template_store
                .write()
                .map_err(|_| BridgeError::new("As perguntas salvas não estão disponíveis"))?;
            store
                .save_custom_template(id, title, prompt)
                .map_err(|e| BridgeError::new(e.to_string()))?;
            let all = store.all_templates();
            drop(store);
            state.push("meeting.changed", Value::Null);
            Ok(serde_json::to_value(all)?)
        }
        "meetings.deleteRecipe" => {
            let id = req_str(params, "id")?;
            let mut store = state
                .ask_template_store
                .write()
                .map_err(|_| BridgeError::new("As perguntas salvas não estão disponíveis"))?;
            store
                .delete_custom_template(&id)
                .map_err(|e| BridgeError::new(e.to_string()))?;
            let all = store.all_templates();
            drop(store);
            state.push("meeting.changed", Value::Null);
            Ok(serde_json::to_value(all)?)
        }
        "meetings.ask" => {
            let question = opt_str(params, "question");
            let recipe = opt_str(params, "recipe");
            let meeting_id = opt_str(params, "meetingId");
            let ans = state
                .ask_meeting(question.as_deref(), recipe.as_deref(), meeting_id.as_deref())
                .map_err(|e| BridgeError::new(e.to_string()))?;
            Ok(serde_json::to_value(ans)?)
        }
        "meetings.notes" => {
            let text = req_str(params, "text")?;
            let session = opt_str(params, "session");
            // The recording these notes belong to, so a window can tell them apart.
            let written = state
                .meeting
                .lock()
                .ok()
                .and_then(|mut m| {
                    m.update_notes(session.as_deref(), text.clone())
                        .then(|| m.started_at_iso.clone())
                });
            let ok = written.is_some();
            if let Some(started_at) = written {
                state.save_meeting_notes_for_recovery();
                // Every window keeps its own copy of the live meeting; this keeps
                // them current without the full reload "meeting.changed" causes.
                state.push("meeting.notes", json!({ "session": started_at, "text": text }));
            }
            Ok(json!({ "ok": ok }))
        }
        "meetings.fileSaved" => {
            if let Some(meeting_id) = opt_str(params, "meetingId") {
                let dismiss = opt_bool(params, "dismiss").unwrap_or(false);
                if dismiss {
                    if let Ok(mut m) = state.meeting.lock() {
                        if m.saved_meeting_id.as_deref() == Some(&meeting_id) {
                            m.saved_filing_dismissed = true;
                        }
                    }
                    state.push("meeting.changed", Value::Null);
                } else if let Some(new_name) = opt_str(params, "newFolderName")
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                {
                    if let Ok(folder) = create_folder(&state.store, &new_name, Some(&meeting_id)) {
                        if let Ok(mut m) = state.meeting.lock() {
                            if m.saved_meeting_id.as_deref() == Some(&meeting_id) {
                                m.saved_folder_id = Some(folder.id);
                                m.saved_folder_name = Some(folder.name);
                                m.saved_filed_reason = None;
                            }
                        }
                    }
                    state.push("feed.changed", Value::Null);
                    state.push("meeting.changed", Value::Null);
                } else if let Some(folder_id) = opt_str(params, "folderId").filter(|s| !s.is_empty()) {
                    let _ = add_to_folder(&state.store, &meeting_id, &folder_id);
                    let fname = ensure_built_in_folders(&state.store)
                        .ok()
                        .and_then(|fs| fs.into_iter().find(|f| f.id == folder_id).map(|f| f.name));
                    if let Ok(mut m) = state.meeting.lock() {
                        if m.saved_meeting_id.as_deref() == Some(&meeting_id) {
                            m.saved_folder_id = Some(folder_id);
                            m.saved_folder_name = fname;
                            m.saved_filed_reason = None;
                        }
                    }
                    state.push("feed.changed", Value::Null);
                    state.push("meeting.changed", Value::Null);
                }
            }
            Ok(serde_json::to_value(state.meetings_today_dto())?)
        }
        "meetings.update" => {
            let id = req_str(params, "id")?;
            let mut rec = state
                .store
                .get_meeting(&id)?
                .ok_or_else(|| BridgeError::new("Reunião não encontrada"))?;
            if let Some(v) = params.get("customTitle") {
                if let Some(s) = v.as_str() {
                    let t = s.trim();
                    if !t.is_empty() {
                        rec.title = t.to_string();
                    }
                }
            }
            if let Some(v) = params.get("userNotes") {
                rec.user_notes = v.as_str().map(String::from);
            }
            if let Some(v) = params.get("postMeetingNotes") {
                rec.post_meeting_notes = v.as_str().map(String::from);
            }
            // The notes ("ata") edited by hand: the task list follows the `- [ ]` items in them.
            if let Some(md) = params.get("enhancedNotes").and_then(Value::as_str) {
                let md = md.trim();
                if let Some(tasks) = crate::app_state::tasks_after_edit(&rec.action_items, md) {
                    rec.action_items = tasks;
                }
                rec.enhanced_notes = (!md.is_empty()).then(|| md.to_string());
                rec.enhanced_notes_engine = Some("Editada por você".to_string());
            }
            if let Some(pinned) = opt_bool(params, "pinned") {
                rec.pinned = pinned;
            }
            if let Some(v) = params.get("folderId") {
                let fid = v.as_str().filter(|s| !s.is_empty()).map(String::from);
                if let Some(ref f) = fid {
                    let folders = ensure_built_in_folders(&state.store)
                        .map_err(|e| BridgeError::new(e.to_string()))?;
                    if !folders.iter().any(|x| x.id == *f) {
                        return Err(BridgeError::new("Projeto não encontrado"));
                    }
                }
                rec.folder_id = fid;
            }
            state.store.insert_meeting(&rec)?;
            let _ = state.archive.write_meeting(&rec);
            state.memory.index_meeting(&rec);
            state.push("feed.changed", Value::Null);
            Ok(serde_json::to_value(rec.to_detail())?)
        }
        "meetings.toggleActionItem" => {
            let id = req_str(params, "id")?;
            let mut rec = state
                .store
                .get_meeting(&id)?
                .ok_or_else(|| BridgeError::new("Reunião não encontrada"))?;
            let item_id = opt_str(params, "actionItemId");
            let text = req_str(params, "text")?;
            let done_override = opt_bool(params, "done");

            let mut matched = false;
            for ai in &mut rec.action_items {
                let id_match = item_id
                    .as_deref()
                    .and_then(|aid| ai.id.as_deref().map(|existing| existing == aid))
                    .unwrap_or(false);
                if id_match || ai.text == text {
                    ai.done = done_override.unwrap_or(!ai.done);
                    matched = true;
                    break;
                }
            }
            if !matched {
                rec.action_items.push(ActionItem {
                    id: item_id.or_else(|| Some(Uuid::new_v4().to_string())),
                    text,
                    owner: opt_str(params, "owner"),
                    due: opt_str(params, "due"),
                    done: done_override.unwrap_or(true),
                    seconds: params.get("seconds").and_then(Value::as_f64),
                });
            }
            state.store.insert_meeting(&rec)?;
            let _ = state.archive.write_meeting(&rec);
            state.memory.index_meeting(&rec);
            Ok(serde_json::to_value(rec.to_detail())?)
        }
        "meetings.renameSpeaker" => {
            let id = req_str(params, "id")?;
            let key = req_str(params, "speakerKey")?;
            let label = req_str(params, "label")?;
            let mut rec = state
                .store
                .get_meeting(&id)?
                .ok_or_else(|| BridgeError::new("Reunião não encontrada"))?;
            let trimmed = label.trim();
            let was = crate::meetings::names::shown_name(&rec, &key);
            if trimmed.is_empty() {
                rec.speaker_aliases.remove(&key);
            } else {
                rec.speaker_aliases.insert(key.clone(), trimmed.to_string());
            }
            // The ata and its tasks were written with the old name: they get the new one too.
            if let (Some(was), Some(now)) = (was, crate::meetings::names::shown_name(&rec, &key)) {
                crate::meetings::names::rename_in_notes(&mut rec, &was, &now);
            }
            state.store.insert_meeting(&rec)?;
            let _ = state.archive.write_meeting(&rec);
            state.memory.index_meeting(&rec);
            Ok(serde_json::to_value(rec.to_detail())?)
        }
        "meetings.regenerateNotes" => {
            let id = req_str(params, "id")?;
            let template_id = opt_str(params, "templateId");
            let rec = state
                .store
                .get_meeting(&id)?
                .ok_or_else(|| BridgeError::new("Reunião não encontrada"))?;
            let s = state.settings.snapshot();
            let tpl = state
                .template_store
                .read()
                // Nothing asked keeps the meeting's template; "" asks for what the settings say.
                .map(|ts| match template_id.as_deref().or(rec.template_id.as_deref()) {
                    Some(id) if !id.is_empty() => ts.template_for(Some(id)),
                    _ => ts.suggested_template(&rec.title, &s.meeting_default_template_id),
                })
                .unwrap_or_else(|_| crate::meetings::MeetingTemplate::built_in_templates().remove(0));
            let lines = rec
                .refined_transcript_md
                .as_deref()
                .or(rec.transcript_md.as_deref())
                .map(|md| parse_transcript_markdown(md, &rec.speaker_aliases))
                .unwrap_or_default();
            struct EnhancingGuard {
                state: Arc<AppState>,
                id: String,
            }
            impl Drop for EnhancingGuard {
                fn drop(&mut self) {
                    if let Ok(mut set) = self.state.enhancing_meeting_ids.lock() {
                        set.remove(&self.id);
                    }
                    self.state.push("meeting.changed", Value::Null);
                }
            }
            if let Ok(mut set) = state.enhancing_meeting_ids.lock() {
                set.insert(id.clone());
            }
            state.push("meeting.changed", Value::Null);
            let _enhancing_guard = EnhancingGuard {
                state: Arc::clone(&state),
                id: id.clone(),
            };
            let synth = state
                .synthesize_meeting_notes_async(
                    &rec.title,
                    &lines,
                    rec.user_notes.as_deref().unwrap_or(""),
                    &tpl,
                    MeetingSummaryStyle::from_wire(&s.meeting_summary_style),
                )
                .await;
            // The meeting as it is now: the user may have edited it while the AI wrote.
            let title_at_start = rec.title.clone();
            let mut rec = state.store.get_meeting(&id)?.unwrap_or(rec);
            // An AI that failed or was stopped doesn't take a good ata away: the plain notes
            // only replace notes that were plain already.
            if crate::meetings::keep::ai_failed(synth.engine_name.as_deref())
                && crate::meetings::keep::notes_worth_keeping(&rec)
            {
                let why = synth
                    .engine_name
                    .as_deref()
                    .and_then(|e| e.strip_prefix(crate::app_state::AI_NOTES_FAILED))
                    .unwrap_or("")
                    .trim()
                    .trim_end_matches('.');
                drop(_enhancing_guard);
                return Err(BridgeError::new(if why == crate::app_state::NOTES_STOPPED {
                    "A IA foi parada. A ata anterior foi mantida.".to_string()
                } else {
                    format!("A IA não escreveu uma ata nova ({why}). A ata anterior foi mantida.")
                }));
            }
            rec.template_id = Some(tpl.id);
            if let Some(title) = synth.suggested_title {
                if rec.title == title_at_start {
                    rec.title = title;
                }
            }
            rec.summary = Some(synth.summary);
            rec.enhanced_notes = Some(synth.enhanced_notes);
            rec.enhanced_notes_engine = synth.engine_name;
            let old_tasks = std::mem::take(&mut rec.action_items);
            rec.action_items = synth
                .action_items
                .into_iter()
                .map(|a| ActionItem {
                    id: Some(a.id),
                    text: a.text,
                    owner: a.owner,
                    due: a.due,
                    done: a.done,
                    seconds: a.seconds,
                })
                .collect();
            crate::meetings::keep::carry_done(&mut rec.action_items, &old_tasks);
            state.store.insert_meeting(&rec)?;
            let _ = state.archive.write_meeting(&rec);
            state.memory.index_meeting(&rec);
            let detail = rec.to_detail();
            drop(_enhancing_guard);
            Ok(serde_json::to_value(detail)?)
        }
        "meetings.restoreNotes" => {
            // "Desfazer" after "Refazer": the ata, its tasks and engine as they were before.
            let id = req_str(params, "id")?;
            let mut rec = state
                .store
                .get_meeting(&id)?
                .ok_or_else(|| BridgeError::new("Reunião não encontrada"))?;
            rec.summary = opt_str(params, "summary");
            rec.enhanced_notes = opt_str(params, "enhancedNotes");
            rec.enhanced_notes_engine = opt_str(params, "enhancedNotesEngine");
            rec.template_id = opt_str(params, "templateId");
            if let Some(items) = params.get("actionItems") {
                rec.action_items = serde_json::from_value(items.clone())?;
            }
            state.store.insert_meeting(&rec)?;
            let _ = state.archive.write_meeting(&rec);
            state.memory.index_meeting(&rec);
            state.push("meeting.changed", Value::Null);
            Ok(serde_json::to_value(rec.to_detail())?)
        }
        "meetings.importAudio" => {
            let files = pick_open_files(
                0,
                "Importar áudio de reunião",
                &[FileDialogFilter {
                    name: "Áudio WAV (*.wav)".to_string(),
                    spec: "*.wav".to_string(),
                }],
                false,
            )
            .unwrap_or_default();
            let Some(path) = files.into_iter().next() else {
                return Ok(json!({ "ok": false }));
            };
            // Reading the file takes a moment; the meeting then opens and shows each step.
            let st = Arc::clone(&state);
            let meeting_id = tokio::task::spawn_blocking(move || st.import_audio_meeting_from_path(&path))
                .await
                .map_err(|e| BridgeError::new(e.to_string()))?
                .map_err(|e| BridgeError::new(e.to_string()))?;
            Ok(json!({ "ok": true, "meetingId": meeting_id }))
        }
        "templates.list" => {
            let all = state
                .template_store
                .read()
                .map(|ts| ts.all_templates())
                .unwrap_or_default();
            Ok(serde_json::to_value(all)?)
        }
        "templates.save" => {
            let id = opt_str(params, "id");
            let name = req_str(params, "name")?;
            let summary = opt_str(params, "summary").unwrap_or_default();
            let raw_sections = params
                .get("sections")
                .and_then(Value::as_array)
                .ok_or_else(|| BridgeError::new("Parâmetros inválidos"))?;
            let sections: Vec<SectionSpec> = raw_sections
                .iter()
                .filter_map(|v| {
                    let obj = v.as_object()?;
                    let title = obj.get("title")?.as_str()?.to_string();
                    let guidance = obj
                        .get("guidance")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let sid = obj
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("section")
                        .to_string();
                    let kind = match obj.get("kind").and_then(Value::as_str).unwrap_or("custom") {
                        "overview" => SectionKind::Overview,
                        "topics" => SectionKind::Topics,
                        "key_points" => SectionKind::KeyPoints,
                        "decisions" => SectionKind::Decisions,
                        "action_items" => SectionKind::ActionItems,
                        "questions" => SectionKind::Questions,
                        "blockers" => SectionKind::Blockers,
                        _ => SectionKind::Custom,
                    };
                    Some(SectionSpec {
                        id: sid,
                        title,
                        guidance,
                        kind,
                    })
                })
                .collect();
            let mut ts = state
                .template_store
                .write()
                .map_err(|_| BridgeError::new("Os modelos de ata estão ocupados. Tente de novo."))?;
            ts.save_custom_template(id, name, summary, sections)?;
            Ok(serde_json::to_value(ts.all_templates())?)
        }
        "templates.delete" => {
            let id = req_str(params, "id")?;
            let mut ts = state
                .template_store
                .write()
                .map_err(|_| BridgeError::new("Os modelos de ata estão ocupados. Tente de novo."))?;
            ts.delete_custom_template(&id)?;
            Ok(serde_json::to_value(ts.all_templates())?)
        }
        "webhooks.deliveries" => {
            let list = state.store.list_webhook_deliveries(Some(50))?;
            Ok(serde_json::to_value(list)?)
        }
        "webhooks.retry" => {
            let id = req_str(params, "id")?;
            let s = state.settings.snapshot();
            if !s.meeting_webhook_allowed() {
                return Err(BridgeError::new(
                    "Os webhooks de reunião estão desligados ou bloqueados pelo modo 100% local.",
                ));
            }
            if let Some(prev) = state.store.get_webhook_delivery(&id)? {
                if prev.webhook_url.trim() != s.meeting_webhook_url.trim() {
                    return Err(BridgeError::new(
                        "O destino do webhook mudou desde a tentativa original.",
                    ));
                }
                let Some(ref mid) = prev.meeting_id else {
                    return Err(BridgeError::new(
                        "A reunião original desta entrega não está disponível.",
                    ));
                };
                let Some(meeting) = state.store.get_meeting(mid)? else {
                    return Err(BridgeError::new(
                        "A reunião original não existe mais, então não dá para refazer o envio do webhook.",
                    ));
                };
                let secret = state
                    .settings
                    .get_secret(SECRET_MEETING_WEBHOOK)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let payload = json!({
                    "event": prev.event,
                    "meeting": meeting.to_detail(),
                    "retriedFromDeliveryId": prev.id,
                    "timestamp": Utc::now().to_rfc3339(),
                });
                let res = state
                    .webhooks
                    .deliver(&s.meeting_webhook_url, &secret, &prev.event, &payload)
                    .await;
                let updated = WebhookDeliveryDTO {
                    id: prev.id,
                    meeting_id: prev.meeting_id,
                    event: prev.event,
                    webhook_url: s.meeting_webhook_url,
                    state: res.state,
                    attempts: prev.attempts + 1,
                    last_error: res.last_error,
                    last_status_code: res.last_status_code.map(|c| c as i64),
                    created_at: prev.created_at,
                    last_attempt_at: res.last_attempt_at,
                    next_attempt_at: None,
                };
                state.store.upsert_webhook_delivery(&updated)?;
            }
            let _keep: HashMap<String, String> = HashMap::new();
            let list = state.store.list_webhook_deliveries(Some(50))?;
            Ok(serde_json::to_value(list)?)
        }
        _ => Err(BridgeError::new("Método de reuniões não tratado")),
    }
}
