use std::sync::Arc;

use chrono::Utc;
use serde_json::{json, Map, Value};
use uuid::Uuid;

use crate::analytics::build_props;
use crate::api::mcp_manager::expand_env_path;
use crate::api::WorkspaceTools;
use crate::app_state::{AppState, HostEvent, Surface};
use crate::db::MAX_BACKUP_BYTES;
use crate::progression::{build_insights_from_store, InsightsTimeRange};
use crate::settings::set_launch_at_login;
use crate::ui::bridge::{opt_bool, opt_str, req_str, BridgeError};
use crate::win32::CapturedKey;
use crate::win32::context::list_running_apps;
use crate::win32::paste::{copy_to_clipboard, deliver_text, PasteDeliveryMode};
use crate::win32::shell::{pick_open_files, pick_save_file, reveal_in_explorer, FileDialogFilter};

pub async fn handle(
    state: Arc<AppState>,
    _surface: Surface,
    method: &str,
    params: &Map<String, Value>,
) -> Result<Value, BridgeError> {
    match method {
        "settings.get" => Ok(serde_json::to_value(state.settings.quick_settings())?),
        "settings.set" => {
            let key = req_str(params, "key")?;
            let value = params
                .get("value")
                .and_then(Value::as_bool)
                .ok_or_else(|| BridgeError::new("Parâmetros inválidos"))?;
            state.settings.update(|s| match key.as_str() {
                "showInDock" => s.show_in_dock = value,
                "launchAtLogin" => s.launch_at_login = value,
                "betaUpdates" => s.beta_updates = value,
                "dictationAtBottom" => {
                    s.dictation_at_bottom = value;
                    s.dictation_indicator_style = if value {
                        "bottomPill".to_string()
                    } else {
                        "notch".to_string()
                    };
                }
                _ => {}
            })?;
            if key == "launchAtLogin" {
                let exe = std::env::current_exe().ok();
                let _ = set_launch_at_login(value, exe.as_deref());
            } else if key == "showInDock" {
                state.emit_host(HostEvent::SetSkipTaskbar(!value));
            } else if key == "dictationAtBottom" {
                state.emit_host(HostEvent::RefreshIndicator);
                state.emit_host(HostEvent::RefreshTrayMenu);
            } else if key == "betaUpdates" {
                state.analytics.set_beta_tester(value);
            }
            Ok(serde_json::to_value(state.settings.quick_settings())?)
        }
        "settings.full" => Ok(serde_json::to_value(state.full_settings_dto())?),
        "settings.update" => {
            let patch = params
                .get("patch")
                .filter(|v| v.is_object())
                .ok_or_else(|| BridgeError::new("Parâmetros inválidos"))?;
            let prev = state.settings.snapshot();
            state.settings.apply_settings_patch(patch)?;
            let next = state.settings.snapshot();
            if prev.app_theme != next.app_theme {
                // The window frame follows the new theme; the handler reads the setting itself.
                state.emit_host(HostEvent::SystemThemeChanged(false));
            }
            if prev.cloud_blocked() != next.cloud_blocked() || prev.local_only_mode != next.local_only_mode {
                state.local_only_changed();
            }
            if prev.analytics_enabled != next.analytics_enabled {
                state.analytics.set_analytics_enabled(next.analytics_enabled);
            }
            if prev.extended_telemetry_enabled != next.extended_telemetry_enabled {
                let source = if !prev.extended_telemetry_enabled
                    && next.extended_telemetry_enabled
                    && !prev.labs_smart_auto_stop_enabled
                    && next.labs_smart_auto_stop_enabled
                    && !patch.get("extendedTelemetryEnabled").is_some_and(Value::is_boolean)
                {
                    "labs_auto_enable"
                } else {
                    "privacy_settings"
                };
                state.analytics.set_extended_telemetry_enabled(
                    next.extended_telemetry_enabled,
                    source,
                );
            }
            if prev.labs_smart_auto_stop_enabled != next.labs_smart_auto_stop_enabled {
                let auto_enabled_extended = !prev.extended_telemetry_enabled
                    && next.extended_telemetry_enabled
                    && !prev.labs_smart_auto_stop_enabled
                    && next.labs_smart_auto_stop_enabled
                    && !patch.get("extendedTelemetryEnabled").is_some_and(Value::is_boolean);
                state.analytics.capture(
                    "labs_feature_flag_changed",
                    build_props([
                        ("flag", json!("smart_auto_stop")),
                        ("enabled", json!(next.labs_smart_auto_stop_enabled)),
                        (
                            "extended_telemetry_enabled",
                            json!(next.effective_extended_telemetry_enabled()),
                        ),
                        ("auto_enabled_extended_telemetry", json!(auto_enabled_extended)),
                    ]),
                );
            }
            if prev.beta_updates != next.beta_updates {
                state.analytics.set_beta_tester(next.beta_updates);
            }
            if prev.launch_at_login != next.launch_at_login {
                let exe = std::env::current_exe().ok();
                let _ = set_launch_at_login(next.launch_at_login, exe.as_deref());
            }
            if prev.show_in_dock != next.show_in_dock {
                state.emit_host(HostEvent::SetSkipTaskbar(!next.show_in_dock));
            }
            if prev.dictation_indicator_style != next.dictation_indicator_style
                || prev.bottom_pill_layout != next.bottom_pill_layout
                || prev.glass_orb_size != next.glass_orb_size
                || prev.glass_orb_tint != next.glass_orb_tint
                || (prev.glass_orb_opacity - next.glass_orb_opacity).abs() > 1e-6
                || (prev.glass_orb_position_x - next.glass_orb_position_x).abs() > 1e-6
                || (prev.glass_orb_position_y - next.glass_orb_position_y).abs() > 1e-6
                || prev.notch_hidden != next.notch_hidden
                || prev.notch_idle_visible != next.notch_idle_visible
                || (prev.dictation_orb_hue - next.dictation_orb_hue).abs() > 1e-6
                || prev.meeting_indicator_style != next.meeting_indicator_style
                || prev.pinned_display_id != next.pinned_display_id
                || prev.microphone_selection != next.microphone_selection
                || prev.input_device_uid != next.input_device_uid
                || prev.follow_system_microphone != next.follow_system_microphone
                || prev.transcription_language != next.transcription_language
                || prev.primed_languages != next.primed_languages
            {
                state.emit_host(HostEvent::RefreshIndicator);
                state.emit_host(HostEvent::RefreshTrayMenu);
            }
            state.sync_hotkey_config();
            state.sync_local_api_server();
            Ok(serde_json::to_value(state.full_settings_dto())?)
        }

        // --- MCP ---
        "mcp.status" => Ok(mcp_status_json(&state)),
        "mcp.setEnabled" => {
            let enabled = params
                .get("enabled")
                .and_then(Value::as_bool)
                .ok_or_else(|| BridgeError::new("Parâmetros inválidos"))?;
            state.settings.update(|s| {
                s.mcp_server_enabled = enabled;
            })?;
            let val = mcp_status_json(&state);
            state.push("mcp.changed", val.clone());
            Ok(val)
        }
        "mcp.refresh" => {
            let val = mcp_status_json(&state);
            state.push("mcp.changed", val.clone());
            Ok(val)
        }
        "mcp.check" => {
            let val = mcp_check_json(&state);
            Ok(val)
        }
        "mcp.register" => {
            let id = req_str(params, "id")?;
            state
                .mcp_manager
                .connect_client(&id)
                .map_err(|e| BridgeError::new(e.to_string()))?;
            let status_val = mcp_status_json(&state);
            state.push("mcp.changed", status_val);
            Ok(mcp_check_json(&state))
        }
        "mcp.openClient" => {
            let id = req_str(params, "id")?;
            let prompt = opt_str(params, "prompt");
            let mut copied = false;
            if let Some(ref p) = prompt {
                if !p.trim().is_empty() && copy_to_clipboard(p).is_ok() {
                    copied = true;
                }
            }
            let snap = state.mcp_manager.clients_snapshot(state.settings.snapshot().mcp_server_enabled);
            let client = snap
                .clients
                .iter()
                .find(|c| c.id == id)
                .ok_or_else(|| BridgeError::new(format!("App desconhecido: {id}")))?;
            if let Some(ref cfg) = client.config_path {
                let p = expand_env_path(cfg);
                if p.exists() {
                    let _ = reveal_in_explorer(&p);
                }
            }
            Ok(json!({
                "opened": client.detected,
                "clientId": client.id,
                "clientName": client.name,
                "method": if copied { "clipboard" } else { "config" },
                "copiedToClipboard": copied,
                "message": client.manual_note,
            }))
        }

        // --- Apple Notes (always disabled on Windows) ---
        "appleNotes.status"
        | "appleNotes.configure"
        | "appleNotes.syncAll"
        | "appleNotes.openNote"
        | "appleNotes.openFolder"
        | "appleNotes.openPrivacy" => {
            if matches!(method, "appleNotes.openNote" | "appleNotes.openFolder" | "appleNotes.openPrivacy") {
                return Ok(json!({ "ok": false }));
            }
            Ok(json!({
                "enabled": false,
                "folderName": "Entrelinhas",
                "accountName": "",
                "includeTranscript": false,
                "availableAccounts": [],
                "permissionStatus": "notDetermined",
                "isSyncing": false,
                "progressCompleted": 0,
                "progressTotal": 0,
                "syncedCount": 0,
                "totalCount": 0,
                "lastSyncedAt": null,
                "lastSummary": null,
                "lastError": null,
            }))
        }
        "appleNotes.syncMeeting" => Ok(json!({
            "ok": false,
            "synced": false,
            "skipped": true,
            "action": null,
            "error": "A sincronização com o Apple Notes só está disponível no macOS.",
        })),

        // --- Local iOS Sync (macOS Bonjour/AWDL feature; disabled on Windows) ---
        "localSync.status"
        | "localSync.setEnabled"
        | "localSync.startPairing"
        | "localSync.cancelPairing"
        | "localSync.unpairDevice" => Ok(json!({
            "enabled": false,
            "isRunning": false,
            "serviceName": null,
            "listeningPort": null,
            "pairedDevices": [],
            "activePairing": null,
            "lastSyncedAt": null,
            "lastSummary": null,
            "lastError": null,
            "pendingTranscriptions": 0,
            "isTranscribingMobileAudio": false,
        })),

        // --- Backup ---
        "backup.exportLocal" => {
            let default_name = format!(
                "Entrelinhas-{}.entrelinhasbackup",
                Utc::now().format("%Y-%m-%d")
            );
            let Some(path) = pick_save_file(
                0,
                "Exportar backup do Entrelinhas",
                &default_name,
                Some("entrelinhasbackup"),
                &[FileDialogFilter {
                    name: "Backup do Entrelinhas (*.entrelinhasbackup)".to_string(),
                    spec: "*.entrelinhasbackup".to_string(),
                }],
            )
            .unwrap_or(None) else {
                return Ok(json!({
                    "ok": false,
                    "cancelled": true,
                    "path": null,
                    "entryCount": 0,
                    "byteSize": 0,
                    "message": null,
                }));
            };
            let _bundle = state.store.export_backup_bundle(&state.settings)?;
            let stats = state.store.export_backup_to_file(&state.settings, &path)?;
            Ok(json!({
                "ok": true,
                "cancelled": false,
                "path": path.to_string_lossy(),
                "entryCount": stats.entry_count + stats.smart_link_count,
                "byteSize": stats.byte_size,
                "message": match stats.entry_count + stats.smart_link_count {
                    1 => "1 item exportado.".to_string(),
                    n => format!("{n} itens exportados."),
                },
            }))
        }
        "backup.importLocal" => {
            let files = pick_open_files(
                0,
                "Importar backup do Entrelinhas",
                &[FileDialogFilter {
                    name: "Backup do Entrelinhas (*.entrelinhasbackup, *.json)".to_string(),
                    spec: "*.entrelinhasbackup;*.json".to_string(),
                }],
                false,
            )
            .unwrap_or_default();
            let Some(path) = files.into_iter().next() else {
                return Ok(json!({
                    "ok": false,
                    "cancelled": true,
                    "path": null,
                    "entryCount": 0,
                    "message": null,
                }));
            };
            if let Ok(meta) = std::fs::metadata(&path) {
                if meta.len() as usize > MAX_BACKUP_BYTES {
                    return Err(BridgeError::new("O arquivo de backup passa do limite de 2 MB."));
                }
            }
            let stats = state.store.import_backup_from_file(&state.settings, &path)?;
            state.sync_local_api_server();
            if let Ok(hh) = state.hotkey_handle.lock() {
                if let Some(ref h) = *hh {
                    h.update_config(state.capture_trigger_config());
                }
            }
            let exe = std::env::current_exe().ok();
            if let Err(err) = set_launch_at_login(state.settings.snapshot().launch_at_login, exe.as_deref()) {
                tracing::warn!(error = %err, "Failed to reconcile launch-at-login after backup import");
            }
            state.push("feed.changed", Value::Null);
            let count = stats.dictionary_imported + stats.smart_links_imported;
            Ok(json!({
                "ok": true,
                "cancelled": false,
                "path": path.to_string_lossy(),
                "entryCount": count,
                "message": if count == 1 {
                    "1 entrada do dicionário e dos links inteligentes restaurada.".to_string()
                } else {
                    format!("{count} entradas do dicionário e dos links inteligentes restauradas.")
                },
            }))
        }

        // --- Live subtitles ---
        "captions.status" => Ok(state.captions_status()),
        "captions.start" => {
            let st = Arc::clone(&state);
            tokio::task::spawn_blocking(move || st.start_captions())
                .await
                .map_err(|e| BridgeError::new(e.to_string()))??;
            Ok(state.captions_status())
        }
        "captions.stop" => {
            let st = Arc::clone(&state);
            let _ = tokio::task::spawn_blocking(move || st.stop_captions()).await;
            Ok(state.captions_status())
        }
        "captions.setKey" => {
            state.set_soniox_key(&req_str(params, "key")?)?;
            Ok(state.captions_status())
        }
        "captions.clearKey" => {
            state.clear_soniox_key()?;
            Ok(state.captions_status())
        }
        "captions.setTextSize" => {
            let size = params
                .get("size")
                .and_then(Value::as_u64)
                .ok_or_else(|| BridgeError::new("Parâmetros inválidos"))?;
            state.set_captions_text_size(size as u32)?;
            Ok(state.captions_status())
        }
        "captions.setMeetingsLive" => {
            let on = params
                .get("on")
                .and_then(Value::as_bool)
                .ok_or_else(|| BridgeError::new("Parâmetros inválidos"))?;
            state.set_meetings_live(on)?;
            Ok(state.captions_status())
        }
        "captions.setDraft" => {
            let on = params
                .get("on")
                .and_then(Value::as_bool)
                .ok_or_else(|| BridgeError::new("Parâmetros inválidos"))?;
            let st = Arc::clone(&state);
            tokio::task::spawn_blocking(move || st.set_captions_draft(on))
                .await
                .map_err(|e| BridgeError::new(e.to_string()))??;
            Ok(state.captions_status())
        }
        "captions.setEngine" => {
            let local = match req_str(params, "engine")?.as_str() {
                "local" => true,
                "soniox" => false,
                _ => return Err(BridgeError::new("Parâmetros inválidos")),
            };
            let st = Arc::clone(&state);
            tokio::task::spawn_blocking(move || st.set_captions_engine(local))
                .await
                .map_err(|e| BridgeError::new(e.to_string()))??;
            Ok(state.captions_status())
        }
        "captions.installDraft" => {
            state.install_draft_models()?;
            Ok(state.captions_status())
        }
        "captions.removeDraft" => {
            let st = Arc::clone(&state);
            tokio::task::spawn_blocking(move || st.remove_draft_models())
                .await
                .map_err(|e| BridgeError::new(e.to_string()))??;
            Ok(state.captions_status())
        }

        // --- Simultaneous interpretation ---
        "interpret.status" => Ok(state.interpret_status()),
        "interpret.set" => {
            state.set_interpret(params)?;
            Ok(state.interpret_status())
        }
        "interpret.setVoice" => {
            state.set_interpret_voice(&req_str(params, "lang")?, &req_str(params, "voice")?)?;
            Ok(state.interpret_status())
        }
        "interpret.preview" => {
            state.interpret_preview(&req_str(params, "lang")?).await?;
            Ok(state.interpret_status())
        }
        "interpret.setElevenKey" => {
            state.set_eleven_key(&req_str(params, "key")?)?;
            Ok(state.interpret_status())
        }
        "interpret.clearElevenKey" => {
            state.clear_eleven_key()?;
            Ok(state.interpret_status())
        }
        "interpret.installCable" => {
            state.install_cable()?;
            Ok(state.interpret_status())
        }
        "interpret.restoreSpeaker" => {
            tokio::task::spawn_blocking(crate::interpret::endpoints::restore_speaker)
                .await
                .map_err(|e| BridgeError::new(e.to_string()))??;
            state.interpret_changed();
            Ok(state.interpret_status())
        }

        // --- Support ---
        "support.submit" => {
            let kind = req_str(params, "kind")?;
            let message = req_str(params, "message")?;
            let severity = opt_str(params, "severity").unwrap_or_else(|| "normal".to_string());
            let ticket_id = Uuid::new_v4().simple().to_string()[..8].to_uppercase();
            std::fs::create_dir_all(&state.paths.logs_dir).ok();
            let ticket_path = state
                .paths
                .logs_dir
                .join(format!("support_{ticket_id}.json"));
            let payload = json!({
                "ticketId": ticket_id,
                "kind": kind,
                "severity": severity,
                "message": message,
                "createdAt": Utc::now().to_rfc3339(),
                "version": env!("CARGO_PKG_VERSION"),
                "os": "windows",
            });
            let _ = crate::paths::atomic_write(
                &ticket_path,
                &serde_json::to_vec_pretty(&payload).unwrap_or_default(),
            );
            Ok(json!({
                "ok": true,
                "ticketId": ticket_id,
                "state": "savedLocally",
                "t3Dispatched": false,
            }))
        }

        // --- Microphone routing & test ---
        "mic.refresh" => {
            // Onboarding's "Check again": a mic plugged in or allowed in Windows
            // privacy settings unblocks the flow without a restart.
            let dto = state.full_settings_dto();
            state.push_onboarding_changed();
            Ok(serde_json::to_value(dto)?)
        }
        "mic.reorder" => {
            let uids: Vec<String> = params
                .get("uids")
                .and_then(Value::as_array)
                .ok_or_else(|| BridgeError::new("Parâmetros inválidos"))?
                .iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect();
            state.settings.update(|s| {
                s.microphone_priority_uids = uids;
            })?;
            Ok(serde_json::to_value(state.full_settings_dto())?)
        }
        "mic.forget" => {
            let uid = req_str(params, "uid")?;
            state.settings.update(|s| {
                s.microphone_priority_uids.retain(|x| x != &uid);
                s.microphone_device_names.remove(&uid);
                if s.input_device_uid.as_deref() == Some(uid.as_str()) {
                    s.input_device_uid = None;
                }
            })?;
            Ok(serde_json::to_value(state.full_settings_dto())?)
        }
        "mic.testStart" => {
            state
                .start_mic_test()
                .map_err(|e| BridgeError::new(e.to_string()))?;
            Ok(json!({ "ok": true }))
        }
        "mic.testStop" => {
            state.stop_mic_test();
            Ok(json!({ "ok": true }))
        }

        // --- Picking the trigger by pressing it ---
        "hotkeys.capture" => {
            let answer = state
                .hotkey_handle
                .lock()
                .ok()
                .and_then(|h| h.as_ref().map(|h| h.capture_key()))
                .ok_or_else(|| BridgeError::new("O Entrelinhas não está conseguindo ouvir o teclado. Reinicie o app."))?;
            let captured = tokio::time::timeout(std::time::Duration::from_secs(20), answer).await;
            Ok(match captured {
                Ok(Ok(CapturedKey::Trigger(id))) => {
                    let label = crate::settings::hotkey_trigger_option_name(&id);
                    json!({ "status": "key", "id": id, "label": label, "message": null })
                }
                Ok(Ok(CapturedKey::Refused(why))) => {
                    json!({ "status": "refused", "id": null, "label": null, "message": why })
                }
                other => {
                    // No answer in time: stop keeping the next key from the other apps.
                    if other.is_err() {
                        if let Some(h) = state.hotkey_handle.lock().ok().as_ref().and_then(|h| h.as_ref()) {
                            h.cancel_capture();
                        }
                    }
                    json!({ "status": "cancelled", "id": null, "label": null, "message": null })
                }
            })
        }
        "hotkeys.cancelCapture" => {
            if let Some(h) = state.hotkey_handle.lock().ok().as_ref().and_then(|h| h.as_ref()) {
                h.cancel_capture();
            }
            Ok(json!({ "ok": true }))
        }

        // --- Diagnostics ---
        "diagnostics.pasteTest" => {
            let text = opt_str(params, "text").unwrap_or_else(|| "Teste de colagem do Entrelinhas".to_string());
            let s = state.settings.snapshot();
            let ctx = crate::win32::context::capture_active_window_context(
                &s.ambient_excluded_bundle_ids,
                false,
            );
            let outcome = deliver_text(
                &text,
                true,
                s.copy_to_clipboard_enabled,
                false,
                PasteDeliveryMode::from_wire(&s.paste_delivery_mode),
            )?;
            Ok(json!({
                "deliveryMode": s.paste_delivery_mode,
                "targetApplicationName": ctx.app_name,
                "targetBundleId": ctx.bundle_id,
                "accessibilityTrusted": true,
                "secureInputActive": false,
                "blockingModifierFlags": 0,
                "deliverySucceeded": outcome.pasted || outcome.copied_to_clipboard,
                "failureType": null,
            }))
        }

        // --- Account ---
        // --- Insights & Privacy ---
        "insights.snapshot" => {
            let range = InsightsTimeRange::parse(opt_str(params, "range").as_deref());
            let snap = build_insights_from_store(&state.store, range)?;
            Ok(serde_json::to_value(snap)?)
        }
        "privacy.excludedApps" => Ok(privacy_excluded_apps_json(&state)),
        "privacy.addExcludedApp" => {
            let bid = req_str(params, "bundleId")?;
            state.settings.update(|s| {
                if !s.ambient_excluded_bundle_ids.iter().any(|x| x.eq_ignore_ascii_case(&bid)) {
                    s.ambient_excluded_bundle_ids.push(bid);
                }
            })?;
            Ok(privacy_excluded_apps_json(&state))
        }
        "privacy.removeExcludedApp" => {
            let bid = req_str(params, "bundleId")?;
            state.settings.update(|s| {
                s.ambient_excluded_bundle_ids
                    .retain(|x| !x.eq_ignore_ascii_case(&bid));
            })?;
            Ok(privacy_excluded_apps_json(&state))
        }
        "memory.status" | "memory.rebuild" | "memory.clearAndPause" | "memory.resume" => {
            run_memory_rpc(state, method).await
        }

        // --- Onboarding ---
        "onboarding.reopen" => {
            let step = opt_str(params, "step").unwrap_or_else(|| "welcome".to_string());
            state.reset_onboarding_runtime();
            state.settings.update(|s| {
                s.onboarding_completed = false;
                s.onboarding_has_started = true;
                s.onboarding_resume_step = step.clone();
            })?;
            state.onboarding_enter_step(&step);
            state.analytics.capture(
                "onboarding_started",
                build_props([
                    ("schema_version", json!(2)),
                    ("session_type", json!("reopened")),
                    ("initial_step", json!(step)),
                ]),
            );
            state.emit_host(HostEvent::ShowOnboarding);
            Ok(json!({ "ok": true }))
        }
        "onboarding.state" => Ok(serde_json::to_value(state.onboarding_snapshot_dto())?),
        "onboarding.setStep" => {
            let step = req_str(params, "step")?;
            if !matches!(step.as_str(), "welcome" | "permissions" | "local" | "practice" | "done") {
                return Err(BridgeError::new(format!("Etapa de boas-vindas desconhecida: {step}")));
            }
            let prev_s = state.settings.snapshot();
            state.settings.update(|s| {
                s.onboarding_has_started = true;
                s.onboarding_resume_step = step.clone();
            })?;
            state.onboarding_enter_step(&step);
            let session_type = if prev_s.onboarding_completed {
                "reopened"
            } else {
                "first_run"
            };
            if !prev_s.onboarding_has_started && !prev_s.onboarding_completed {
                state.analytics.capture(
                    "onboarding_started",
                    build_props([
                        ("schema_version", json!(2)),
                        ("session_type", json!("first_run")),
                        ("initial_step", json!(step)),
                    ]),
                );
            }
            state.analytics.capture(
                "onboarding_step_viewed",
                build_props([
                    ("schema_version", json!(2)),
                    ("step", json!(step)),
                    ("step_id", json!(step)),
                    ("session_type", json!(session_type)),
                ]),
            );
            let snap = state.onboarding_snapshot_dto();
            state.push_onboarding_changed();
            Ok(serde_json::to_value(snap)?)
        }
        "onboarding.setLocalOnly" => {
            let enabled = opt_bool(params, "enabled").ok_or_else(|| BridgeError::new("Parâmetros inválidos"))?;
            if state.settings.snapshot().local_only_mode != enabled {
                state.settings.update(|s| s.local_only_mode = enabled)?;
                state.local_only_changed();
            }
            Ok(serde_json::to_value(state.onboarding_snapshot_dto())?)
        }
        "onboarding.requestPermission" => {
            let kind = req_str(params, "kind")?;
            if let Ok(mut onb) = state.onboarding.lock() {
                match kind.as_str() {
                    "accessibility" => onb.accessibility_prompt_fired = true,
                    "inputMonitoring" => onb.input_monitoring_prompt_fired = true,
                    "microphone" => {
                        let _ = crate::win32::shell::open_windows_microphone_privacy();
                    }
                    _ => {}
                }
            }
            Ok(serde_json::to_value(state.onboarding_snapshot_dto())?)
        }
        "onboarding.selectTrigger" => {
            let trigger = req_str(params, "trigger")?;
            state.settings.update(|s| {
                s.hotkey_trigger = trigger;
            })?;
            state.sync_hotkey_config();
            Ok(serde_json::to_value(state.onboarding_snapshot_dto())?)
        }
        "onboarding.selectMic" => {
            let selection = req_str(params, "selection")?;
            state.settings.update(|s| {
                s.microphone_selection = selection.clone();
                if selection == "automatic" || selection == "systemDefault" {
                    s.input_device_uid = None;
                    s.follow_system_microphone = selection == "systemDefault";
                } else {
                    s.input_device_uid = Some(selection);
                    s.follow_system_microphone = false;
                }
            })?;
            Ok(serde_json::to_value(state.onboarding_snapshot_dto())?)
        }
        "onboarding.downloadModel" => {
            let id = {
                let s = state.settings.snapshot();
                if s.selected_model_id.is_empty() {
                    crate::models::DEFAULT_DICTATION_MODEL_ID.to_string()
                } else {
                    s.selected_model_id
                }
            };
            state.spawn_download_dictation_model_with_source(
                &id,
                crate::app_state::indicator_policy::ModelPreparationSource::OnboardingDownload,
            );
            Ok(serde_json::to_value(state.onboarding_snapshot_dto())?)
        }
        "onboarding.skipPractice" => {
            let current_reason = state.onboarding_snapshot_dto().skip_reason;
            if let Ok(mut onb) = state.onboarding.lock() {
                if onb.practice_outcome.is_none() {
                    onb.practice_outcome = Some("skipped".to_string());
                    onb.skip_reason = Some(current_reason.unwrap_or_else(|| "timeout".to_string()));
                }
            }
            state.cancel_onboarding_practice_timer();
            state.settings.update(|s| {
                s.onboarding_resume_step = "done".to_string();
            })?;
            let snap = state.onboarding_snapshot_dto();
            state.analytics.capture(
                "onboarding_practice_resolved",
                build_props([
                    ("schema_version", json!(2)),
                    (
                        "outcome",
                        json!(snap
                            .practice_outcome
                            .clone()
                            .unwrap_or_else(|| "skipped".to_string())),
                    ),
                    (
                        "skip_reason",
                        snap.skip_reason
                            .clone()
                            .map(|r| json!(r))
                            .unwrap_or(Value::Null),
                    ),
                    ("failed_attempts", json!(snap.failed_attempts)),
                ]),
            );
            Ok(serde_json::to_value(snap)?)
        }
        "onboarding.finish" => {
            let current = state.settings.snapshot();
            let snap = state.onboarding_snapshot_dto();
            let enable_agent = opt_bool(params, "enableAgentAccess")
                .unwrap_or(snap.agent_access_enabled);
            let detected_agent_clients_count = state
                .mcp_manager
                .clients_snapshot(current.mcp_server_enabled)
                .clients
                .iter()
                .filter(|c| c.detected)
                .count();
            // In the 100% local mode the question isn't asked, and nothing is connected.
            let has_agent_clients = detected_agent_clients_count > 0 && !current.local_only_mode;
            state.settings.update(|s| {
                s.onboarding_completed = true;
                s.onboarding_resume_step = "done".to_string();
                // The switch only shows when AI tools are detected; like macOS it is
                // authoritative then (on or off) and leaves settings alone otherwise.
                if has_agent_clients {
                    s.agent_access_enabled = enable_agent;
                    s.mcp_server_enabled = enable_agent;
                    s.local_api_enabled = enable_agent;
                }
            })?;
            if has_agent_clients {
                state.sync_local_api_server();
            }
            state.cancel_onboarding_practice_timer();
            if enable_agent && has_agent_clients {
                let _ = state.mcp_manager.connect_all_detected();
            }
            let total_dictations = state.store.count_dictations().unwrap_or(0);
            state.analytics.capture(
                "onboarding_completed",
                build_props([
                    ("schema_version", json!(2)),
                    (
                        "session_type",
                        json!(if current.onboarding_completed {
                            "reopened"
                        } else {
                            "first_run"
                        }),
                    ),
                    ("last_step_id", json!("done")),
                    (
                        "outcome",
                        json!(snap
                            .practice_outcome
                            .unwrap_or_else(|| "unknown".to_string())),
                    ),
                    (
                        "skip_reason",
                        snap.skip_reason.map(|r| json!(r)).unwrap_or(Value::Null),
                    ),
                    ("failed_attempts", json!(snap.failed_attempts)),
                    ("total_dictations", json!(total_dictations)),
                    ("trigger_key", json!(current.hotkey_trigger)),
                    ("mcp_auto_enabled", json!(has_agent_clients && enable_agent)),
                    ("mcp_opted_out", json!(has_agent_clients && !enable_agent)),
                    ("mcp_detected_clients", json!(detected_agent_clients_count)),
                ]),
            );
            state.emit_host(HostEvent::ShowMain { route: None });
            state.emit_host(HostEvent::CloseWindow(Surface::Onboarding));
            state.emit_host(HostEvent::RefreshIndicator);
            Ok(json!({ "ok": true }))
        }

        _ => Err(BridgeError::new("Método de configurações não tratado")),
    }
}

fn privacy_excluded_apps_json(state: &AppState) -> Value {
    let s = state.settings.snapshot();
    let running = list_running_apps();
    let excluded: Vec<Value> = s
        .ambient_excluded_bundle_ids
        .iter()
        .map(|bid| {
            let name = running
                .iter()
                .find(|r| r.bundle_id.eq_ignore_ascii_case(bid))
                .map(|r| r.name.clone())
                .unwrap_or_else(|| bid.clone());
            json!({ "bundleId": bid, "name": name })
        })
        .collect();
    let running_dtos: Vec<Value> = running
        .into_iter()
        .map(|r| json!({ "bundleId": r.bundle_id, "name": r.name }))
        .collect();
    json!({
        "excluded": excluded,
        "runningApps": running_dtos,
    })
}

fn mcp_status_json(state: &AppState) -> Value {
    let enabled = state.settings.snapshot().mcp_server_enabled;
    let snap = state.mcp_manager.clients_snapshot(enabled);
    let exe_path = state.mcp_manager.mcp_exe_path();
    let registered: Vec<String> = snap
        .clients
        .iter()
        .filter(|c| c.connected)
        .map(|c| c.name.clone())
        .collect();
    let known: Vec<String> = snap.clients.iter().map(|c| c.name.clone()).collect();
    let installed: Vec<String> = snap
        .clients
        .iter()
        .filter(|c| c.detected)
        .map(|c| c.name.clone())
        .collect();
    let clients: Vec<Value> = snap
        .clients
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "name": c.name,
                "bundleIds": [],
                "installed": c.detected,
                "auto": c.supports_auto_connect,
                "configPath": c.config_path,
                "manualHint": c.manual_note,
                "supportsDeepLink": false,
            })
        })
        .collect();

    let health = if !enabled {
        "off"
    } else if snap.connected_count > 0 {
        "ok"
    } else {
        "warn"
    };

    let config_json = serde_json::to_string_pretty(&json!({
        "mcpServers": {
            "entrelinhas": {
                "command": exe_path,
                "args": ["--mcp"]
            }
        }
    }))
    .unwrap_or_default();
    let codex_toml = format!(
        "[mcp_servers.entrelinhas]\ncommand = \"{}\"\nargs = [\"--mcp\"]\n",
        exe_path.replace('\\', "\\\\")
    );
    let claude_cli_command = format!("claude mcp add -s user entrelinhas -- \"{exe_path}\" --mcp");

    json!({
        "enabled": enabled,
        "active": snap.active,
        "scriptPath": exe_path,
        "command": snap.command,
        "registeredClients": registered,
        "knownClients": known,
        "installedClients": installed,
        "clients": clients,
        "health": health,
        "lastCheck": null,
        "configJson": config_json,
        "codexToml": codex_toml,
        "claudeCliCommand": claude_cli_command,
    })
}

fn mcp_check_json(state: &AppState) -> Value {
    let enabled = state.settings.snapshot().mcp_server_enabled;
    let snap = state.mcp_manager.clients_snapshot(enabled);
    let tool_count = WorkspaceTools::all_tools().len();
    let clients: Vec<Value> = snap
        .clients
        .iter()
        .map(|c| {
            let st = if !enabled {
                "disabled"
            } else if !c.detected {
                "notInstalled"
            } else if c.connected {
                "ok"
            } else if c.supports_auto_connect {
                "notRegistered"
            } else {
                "manual"
            };
            let detail = match st {
                "disabled" => "Ative o acesso MCP primeiro.",
                "notInstalled" => "App não encontrado neste computador.",
                "ok" => "Registrado com entrelinhas.exe --mcp.",
                "notRegistered" => "Clique em Conectar para gravar a configuração.",
                _ => "Precisa de configuração manual.",
            };
            json!({
                "id": c.id,
                "name": c.name,
                "state": st,
                "detail": detail,
            })
        })
        .collect();

    json!({
        "serverOK": true,
        "toolCount": tool_count,
        "serverDetail": format!("{tool_count} ferramentas disponíveis via stdio JSON-RPC"),
        "clients": clients,
        "checkedAt": Utc::now().to_rfc3339(),
    })
}

async fn run_memory_rpc(state: Arc<AppState>, method: &str) -> Result<Value, BridgeError> {
    let method_owned = method.to_string();
    let st = Arc::clone(&state);
    let dto = tokio::task::spawn_blocking(move || match method_owned.as_str() {
        "memory.status" => Ok(st.memory_status_dto()),
        "memory.rebuild" => st.rebuild_memory_index(),
        "memory.clearAndPause" => st.clear_and_pause_memory_index(),
        "memory.resume" => st.resume_memory_index(),
        other => Err(anyhow::anyhow!("Unhandled memory method '{other}'")),
    })
    .await
    .map_err(|e| BridgeError::new(e.to_string()))?
    .map_err(|e| BridgeError::new(e.to_string()))?;
    Ok(serde_json::to_value(dto)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::AppPaths;

    // ── Onboarding first activation ───────────────────────────────────────

    async fn onboarding_state() -> (tempfile::TempDir, Arc<AppState>) {
        let tmp = tempfile::tempdir().unwrap();
        let state = AppState::new(AppPaths::from_root(tmp.path()), tokio::runtime::Handle::current())
            .unwrap();
        (tmp, state)
    }

    fn params(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn onboarding_selected_mic_round_trips_through_select_mic() {
        let (_tmp, state) = onboarding_state().await;
        for selection in ["automatic", "systemDefault", "usb-mic-uid-1"] {
            let snap = handle(
                Arc::clone(&state),
                Surface::Onboarding,
                "onboarding.selectMic",
                &params(json!({ "selection": selection })),
            )
            .await
            .unwrap();
            assert_eq!(snap["selectedMic"], selection, "selection {selection} must round-trip");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn onboarding_practice_gate_starts_locked_and_resolves_on_skip() {
        let (_tmp, state) = onboarding_state().await;
        let snap = handle(
            Arc::clone(&state),
            Surface::Onboarding,
            "onboarding.setStep",
            &params(json!({ "step": "practice" })),
        )
        .await
        .unwrap();
        assert_eq!(snap["step"], "practice");
        assert_eq!(snap["stepIndex"], 3);
        assert_eq!(snap["canContinuePractice"], false);
        assert_eq!(snap["showsMicrophonePicker"], true);
        assert!(snap["skipReason"].is_null(), "skip stays hidden before any failure or timeout");

        // Two failed attempts unlock the escape hatch.
        state.record_onboarding_practice_failure(true);
        let snap = state.onboarding_snapshot_dto();
        assert_eq!(snap.failed_attempts, 1);
        assert!(snap.last_failure_was_microphone_start);
        assert!(snap.skip_reason.is_none());
        state.record_onboarding_practice_failure(false);
        let snap = state.onboarding_snapshot_dto();
        assert_eq!(snap.skip_reason.as_deref(), Some("attempt_failed"));
        assert!(!snap.last_failure_was_microphone_start);

        let snap = handle(Arc::clone(&state), Surface::Onboarding, "onboarding.skipPractice", &Map::new())
            .await
            .unwrap();
        assert_eq!(snap["practiceOutcome"], "skipped");
        assert_eq!(snap["canContinuePractice"], true);
        assert_eq!(snap["showsMicrophonePicker"], false);
        assert!(snap["skipReason"].is_null());
        assert_eq!(state.onboarding.lock().unwrap().skip_reason.as_deref(), Some("attempt_failed"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn local_only_picked_in_onboarding_closes_every_cloud_door_and_reopens_it() {
        let (_tmp, state) = onboarding_state().await;
        state.settings.set_secret(crate::settings::SECRET_SONIOX_API_KEY, "chave-de-teste-1234").unwrap();
        state.settings.set_secret(crate::app_state::SECRET_BYOK_API_KEY, "sk-teste").unwrap();
        state.settings.update(|s| s.ai_processing_mode = "byok".into()).unwrap();
        assert!(state.soniox_key().is_some());

        let set = |on: bool| {
            let state = Arc::clone(&state);
            async move {
                handle(state, Surface::Onboarding, "onboarding.setLocalOnly", &params(json!({ "enabled": on }))).await.unwrap()
            }
        };
        assert_eq!(set(true).await["localOnly"], true);
        assert!(state.soniox_key().is_none());
        assert!(state.start_captions().is_err());
        assert_eq!(state.captions_status()["blocked"], true);
        assert_eq!(state.captions_status()["engine"], "local", "a saved key doesn't count");
        assert_eq!(state.captions_status()["hasKey"], true, "the key stays saved");
        assert_eq!(state.interpret_status()["blocked"], true);
        assert!(state.set_interpret(&params(json!({ "enabled": true }))).is_err());
        let cfg = state.ai_config();
        assert!(cfg.cloud_blocked);
        assert_eq!(cfg.mode, crate::ai::AIProcessingMode::Auto, "a key has no part in it");
        assert!(state.local_api.lock().unwrap().is_none());

        assert_eq!(set(false).await["localOnly"], false);
        assert!(state.soniox_key().is_some());
        assert_eq!(state.captions_status()["blocked"], false);
        assert_eq!(state.captions_status()["engine"], "soniox");
        assert!(state.set_captions_engine(true).is_err(), "no models here yet");
        assert_eq!(state.ai_config().mode, crate::ai::AIProcessingMode::Byok, "the earlier choice is back");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn onboarding_rejects_unknown_steps() {
        let (_tmp, state) = onboarding_state().await;
        let res = handle(
            Arc::clone(&state),
            Surface::Onboarding,
            "onboarding.setStep",
            &params(json!({ "step": "bogus" })),
        )
        .await;
        assert!(res.is_err());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn onboarding_reopen_resets_runtime_state() {
        let (_tmp, state) = onboarding_state().await;
        {
            let mut onb = state.onboarding.lock().unwrap();
            onb.practice_outcome = Some("transcribed".into());
            onb.practice_preview = Some("old words".into());
            onb.delivered_app_name = Some("Notepad".into());
            onb.failed_attempts = 3;
            onb.last_failure_was_mic_start = true;
            onb.is_finishing_capture = true;
            onb.skip_delay_elapsed = true;
        }
        let gen_before = state.onboarding.lock().unwrap().practice_timer_generation;
        handle(Arc::clone(&state), Surface::Main, "onboarding.reopen", &params(json!({ "step": "welcome" })))
            .await
            .unwrap();
        let onb = state.onboarding.lock().unwrap().clone();
        assert!(onb.practice_outcome.is_none());
        assert!(onb.practice_preview.is_none());
        assert!(onb.delivered_app_name.is_none());
        assert_eq!(onb.failed_attempts, 0);
        assert!(!onb.last_failure_was_mic_start);
        assert!(!onb.is_finishing_capture);
        assert!(!onb.skip_delay_elapsed);
        assert_ne!(onb.practice_timer_generation, gen_before, "any armed timer must be invalidated");
        let s = state.settings.snapshot();
        assert!(!s.onboarding_completed);
        assert_eq!(s.onboarding_resume_step, "welcome");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn onboarding_snapshot_model_is_not_ready_while_downloading() {
        let (_tmp, state) = onboarding_state().await;
        let model_id = state.onboarding_snapshot_dto().model.id;
        {
            let mut dl = state.downloads.lock().unwrap();
            dl.dictation_active.insert(model_id.clone(), crate::models::DownloadCancelToken::new());
            dl.dictation_status.insert(
                model_id.clone(),
                crate::app_state::DownloadStatus {
                    progress: 0.42,
                    status_text: Some("Downloading Parakeet v3…".into()),
                    error: None,
                    phase: crate::models::DownloadPhase::Downloading,
                },
            );
        }
        let snap = state.onboarding_snapshot_dto();
        assert!(!snap.model.ready);
        assert!(snap.model.is_downloading);
        assert!((snap.model.progress - 0.42).abs() < 1e-9);
        assert_eq!(snap.model.status_text.as_deref(), Some("Downloading Parakeet v3…"));

        {
            let mut dl = state.downloads.lock().unwrap();
            dl.dictation_active.remove(&model_id);
            dl.dictation_status.insert(
                model_id.clone(),
                crate::app_state::DownloadStatus {
                    progress: 0.0,
                    status_text: None,
                    error: Some("network down".into()),
                    phase: crate::models::DownloadPhase::Preparing,
                },
            );
        }
        let snap = state.onboarding_snapshot_dto();
        assert!(!snap.model.ready);
        assert_eq!(snap.model.error.as_deref(), Some("network down"));
        state.arm_onboarding_practice();
        assert_eq!(state.onboarding_snapshot_dto().skip_reason.as_deref(), Some("model_error"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn onboarding_practice_reports_already_activated_after_earlier_dictation() {
        let (_tmp, state) = onboarding_state().await;
        state
            .store
            .insert_dictation(&crate::db::DictationRecord {
                id: "d1".into(),
                title: "Hello".into(),
                text: "Hello there".into(),
                raw_text: None,
                created_at: Utc::now().to_rfc3339(),
                app_name: None,
                bundle_id: None,
                url: None,
                duration_seconds: 1.0,
                word_count: 2,
                folder_path: None,
                audio_path: None,
                tags: Vec::new(),
                context_json: None,
                mode: "dictation".into(),
                external_id: None,
            })
            .unwrap();
        let snap = handle(
            Arc::clone(&state),
            Surface::Onboarding,
            "onboarding.setStep",
            &params(json!({ "step": "practice" })),
        )
        .await
        .unwrap();
        assert_eq!(snap["practiceOutcome"], "already_activated");
        assert_eq!(snap["canContinuePractice"], true);
        assert!(snap["practicePreview"].is_null());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn onboarding_finish_defaults_agent_access_and_completes() {
        let (_tmp, state) = onboarding_state().await;
        assert!(state.onboarding_snapshot_dto().agent_access_enabled, "first run starts with the switch on");
        let res = handle(Arc::clone(&state), Surface::Onboarding, "onboarding.finish", &params(json!({ "enableAgentAccess": false })))
            .await
            .unwrap();
        assert_eq!(res["ok"], true);
        let s = state.settings.snapshot();
        assert!(s.onboarding_completed);
        assert_eq!(s.onboarding_resume_step, "done");
        // Reopening starts the switch from what the user chose.
        handle(Arc::clone(&state), Surface::Main, "onboarding.reopen", &Map::new()).await.unwrap();
        let s = state.settings.snapshot();
        let expected = s.agent_access_enabled || s.mcp_server_enabled || s.local_api_enabled;
        assert_eq!(state.onboarding_snapshot_dto().agent_access_enabled, expected);
    }
}
