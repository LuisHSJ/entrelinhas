use std::collections::HashMap;

use anyhow::Context;
use muda::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

const TRAY_IDLE_PNG: &[u8] = include_bytes!("../../assets/tray_idle.png");
const TRAY_RECORDING_PNG: &[u8] = include_bytes!("../../assets/tray_recording.png");
const TRAY_MEETING_PNG: &[u8] = include_bytes!("../../assets/tray_meeting.png");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayVisualState {
    Idle,
    Recording,
    Meeting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayMenuContext {
    pub is_dictating: bool,
    pub is_meeting_recording: bool,
    pub meeting_paused: bool,
    pub meeting_title: Option<String>,
    pub has_last_transcript: bool,
    pub mic_selection: String,
    pub mics: Vec<(String, String)>, // (uid, name)
    pub indicator_style: String,
    pub transcription_language: String,
    pub primed_languages: Vec<String>,
    pub captions_running: bool,
}

impl Default for TrayMenuContext {
    fn default() -> Self {
        Self {
            is_dictating: false,
            is_meeting_recording: false,
            meeting_paused: false,
            meeting_title: None,
            has_last_transcript: false,
            mic_selection: "automatic".to_string(),
            mics: Vec::new(),
            indicator_style: "bottomPill".to_string(),
            transcription_language: "auto".to_string(),
            primed_languages: Vec::new(),
            captions_running: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayAction {
    OpenMain,
    ToggleDictation,
    StartMemo,
    PasteLastTranscript,
    ToggleMeeting,
    ToggleMeetingPause,
    BookmarkMeeting,
    OpenCompanion,
    ToggleCaptions,
    SelectMicrophone(String),
    SelectIndicatorStyle(String),
    SelectLanguage(String),
    OpenSettings,
    Quit,
}

const INDICATOR_STYLE_OPTIONS: &[(&str, &str)] = &[
    ("bottomPill", "Pílula inferior"),
    ("glassOrb", "Orbe de vidro"),
    ("notch", "Barra superior"),
    ("caretDot", "Ponto no cursor"),
];

struct MenuIds {
    open: MenuId,
    dictate: MenuId,
    memo: MenuId,
    paste_last: MenuId,
    meeting: MenuId,
    meeting_pause: MenuId,
    meeting_bookmark: MenuId,
    meeting_companion: MenuId,
    captions: MenuId,
    mic_items: HashMap<MenuId, String>,
    indicator_items: HashMap<MenuId, String>,
    language_items: HashMap<MenuId, String>,
    settings: MenuId,
    quit: MenuId,
}

/// Windows menus use sentence case (Microsoft style); long meeting titles are cut so the
/// menu stays a readable width.
fn short_title(title: &str) -> String {
    let t = title.trim();
    if t.chars().count() <= 32 {
        t.to_string()
    } else {
        format!("{}\u{2026}", t.chars().take(31).collect::<String>().trim_end())
    }
}

fn short_language_badge(code: &str) -> String {
    let normalized = code.trim().to_ascii_lowercase();
    if normalized.is_empty() || normalized == "auto" {
        "Auto".to_string()
    } else {
        normalized
            .split(['-', '_'])
            .next()
            .unwrap_or(&normalized)
            .to_ascii_uppercase()
    }
}

fn language_display_name(code: &str) -> String {
    let normalized = code.trim().to_ascii_lowercase();
    if normalized.is_empty() || normalized == "auto" {
        return "Detectar automaticamente".to_string();
    }
    let base = normalized.split(['-', '_']).next().unwrap_or(&normalized);
    let label = match base {
        "en" => "Inglês",
        "de" => "Alemão",
        "fr" => "Francês",
        "es" => "Espanhol",
        "it" => "Italiano",
        "pt" => "Português",
        "nl" => "Holandês",
        "sv" => "Sueco",
        "da" => "Dinamarquês",
        "fi" => "Finlandês",
        "nb" | "no" => "Norueguês",
        "pl" => "Polonês",
        "cs" => "Tcheco",
        "el" => "Grego",
        "hu" => "Húngaro",
        "ro" => "Romeno",
        "ru" => "Russo",
        "uk" => "Ucraniano",
        "tr" => "Turco",
        "ar" => "Árabe",
        "hi" => "Híndi",
        "ja" => "Japonês",
        "ko" => "Coreano",
        "zh" => "Chinês",
        "vi" => "Vietnamita",
        _ => return base.to_ascii_uppercase(),
    };
    format!("{label} ({})", base.to_ascii_uppercase())
}

fn build_tray_menu(ctx: &TrayMenuContext) -> anyhow::Result<(Menu, MenuIds)> {
    let menu = Menu::new();
    let item_open = MenuItem::new("Abrir o Entrelinhas", true, None);
    let dict_label = if ctx.is_dictating {
        "Parar o ditado"
    } else {
        "Iniciar o ditado"
    };
    let item_dictate = MenuItem::new(dict_label, true, None);
    let item_memo = MenuItem::new("Gravar um memo de voz", !ctx.is_dictating, None);
    let item_paste = MenuItem::new("Colar a última transcrição", ctx.has_last_transcript, None);

    let meeting_label = if ctx.is_meeting_recording {
        match ctx.meeting_title.as_deref().filter(|t| !t.trim().is_empty()) {
            Some(title) => format!("Parar a gravação de \u{201c}{}\u{201d}", short_title(title)),
            None => "Parar a gravação da reunião".to_string(),
        }
    } else {
        "Gravar uma reunião".to_string()
    };
    let item_meeting = MenuItem::new(&meeting_label, true, None);
    let pause_label = if ctx.meeting_paused {
        "Retomar a gravação"
    } else {
        "Pausar a gravação"
    };
    let item_meeting_pause = MenuItem::new(pause_label, ctx.is_meeting_recording, None);
    let item_meeting_bookmark = MenuItem::new(
        "Marcar este momento",
        ctx.is_meeting_recording && !ctx.meeting_paused,
        None,
    );
    let item_meeting_companion =
        MenuItem::new("Abrir o painel da reunião", ctx.is_meeting_recording, None);

    let captions_label = if ctx.captions_running { "Parar as legendas" } else { "Legendas ao vivo" };
    let item_captions = MenuItem::new(captions_label, true, None);

    let mut mic_items = HashMap::new();
    let mic_sub = Submenu::new("Microfone", true);
    let auto_item = CheckMenuItem::new(
        "Automático",
        true,
        ctx.mic_selection == "automatic",
        None,
    );
    mic_items.insert(auto_item.id().clone(), "automatic".to_string());
    mic_sub.append(&auto_item)?;

    let sys_item = CheckMenuItem::new(
        "Padrão do sistema",
        true,
        ctx.mic_selection == "systemDefault",
        None,
    );
    mic_items.insert(sys_item.id().clone(), "systemDefault".to_string());
    mic_sub.append(&sys_item)?;

    if !ctx.mics.is_empty() {
        mic_sub.append(&PredefinedMenuItem::separator())?;
        for (uid, name) in &ctx.mics {
            let item = CheckMenuItem::new(name, true, ctx.mic_selection == *uid, None);
            mic_items.insert(item.id().clone(), uid.clone());
            mic_sub.append(&item)?;
        }
    }

    let mut indicator_items = HashMap::new();
    let ind_sub = Submenu::new("Indicador de ditado", true);
    for (id, label) in INDICATOR_STYLE_OPTIONS {
        let item = CheckMenuItem::new(*label, true, ctx.indicator_style == *id, None);
        indicator_items.insert(item.id().clone(), (*id).to_string());
        ind_sub.append(&item)?;
    }

    let active_lang = {
        let trimmed = ctx.transcription_language.trim().to_ascii_lowercase();
        if trimmed.is_empty() {
            "auto".to_string()
        } else {
            trimmed
        }
    };
    let mut language_items = HashMap::new();
    let lang_sub = Submenu::new(
        format!("Idioma: {}", short_language_badge(&active_lang)),
        true,
    );
    let auto_lang_item = CheckMenuItem::new("Detectar automaticamente", true, active_lang == "auto", None);
    language_items.insert(auto_lang_item.id().clone(), "auto".to_string());
    lang_sub.append(&auto_lang_item)?;

    let mut listed_langs: Vec<String> = ctx.primed_languages.clone();
    if listed_langs.is_empty() {
        listed_langs.push("en".to_string());
    }
    if active_lang != "auto" && !listed_langs.iter().any(|c| c == &active_lang) {
        listed_langs.push(active_lang.clone());
    }
    if !listed_langs.is_empty() {
        lang_sub.append(&PredefinedMenuItem::separator())?;
        for code in listed_langs {
            let item = CheckMenuItem::new(
                language_display_name(&code),
                true,
                active_lang == code,
                None,
            );
            language_items.insert(item.id().clone(), code);
            lang_sub.append(&item)?;
        }
    }

    let item_settings = MenuItem::new("Configurações…", true, None);
    let item_quit = MenuItem::new("Sair do Entrelinhas", true, None);

    let ids = MenuIds {
        open: item_open.id().clone(),
        dictate: item_dictate.id().clone(),
        memo: item_memo.id().clone(),
        paste_last: item_paste.id().clone(),
        meeting: item_meeting.id().clone(),
        meeting_pause: item_meeting_pause.id().clone(),
        meeting_bookmark: item_meeting_bookmark.id().clone(),
        meeting_companion: item_meeting_companion.id().clone(),
        captions: item_captions.id().clone(),
        mic_items,
        indicator_items,
        language_items,
        settings: item_settings.id().clone(),
        quit: item_quit.id().clone(),
    };

    menu.append(&item_open)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&item_dictate)?;
    menu.append(&item_memo)?;
    menu.append(&item_paste)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&item_meeting)?;
    menu.append(&item_meeting_pause)?;
    menu.append(&item_meeting_bookmark)?;
    menu.append(&item_meeting_companion)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&item_captions)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&mic_sub)?;
    menu.append(&ind_sub)?;
    menu.append(&lang_sub)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&item_settings)?;
    menu.append(&item_quit)?;

    Ok((menu, ids))
}

pub struct TrayController {
    tray: TrayIcon,
    icon_idle: Icon,
    icon_recording: Icon,
    icon_meeting: Icon,
    ids: MenuIds,
    last_ctx: TrayMenuContext,
    icon_events: std::sync::mpsc::Receiver<TrayIconEvent>,
    menu_events: std::sync::mpsc::Receiver<MenuEvent>,
}

impl TrayController {
    /// `wake` is called on every click on the icon or its menu, so the app's loop handles it at
    /// once (it used to look for clicks every 50 ms, which kept it awake all the time).
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> anyhow::Result<Self> {
        let wake = std::sync::Arc::new(wake);
        let (icon_tx, icon_events) = std::sync::mpsc::channel();
        let (menu_tx, menu_events) = std::sync::mpsc::channel();
        let w = wake.clone();
        TrayIconEvent::set_event_handler(Some(move |ev| {
            let _ = icon_tx.send(ev);
            w();
        }));
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |ev: MenuEvent| {
            let _ = menu_tx.send(ev);
            wake();
        })));
        let icon_idle = decode_tray_icon(TRAY_IDLE_PNG)?;
        let icon_recording = decode_tray_icon(TRAY_RECORDING_PNG)?;
        let icon_meeting = decode_tray_icon(TRAY_MEETING_PNG)?;

        let ctx = TrayMenuContext::default();
        let (menu, ids) = build_tray_menu(&ctx)?;

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Entrelinhas")
            .with_icon(icon_idle.clone())
            .build()
            .context("Failed to create Windows system tray icon")?;

        Ok(Self {
            tray,
            icon_idle,
            icon_recording,
            icon_meeting,
            ids,
            last_ctx: ctx,
            icon_events,
            menu_events,
        })
    }

    pub fn set_state(&self, state: TrayVisualState) {
        let (icon, tooltip) = match state {
            TrayVisualState::Idle => (&self.icon_idle, "Entrelinhas"),
            TrayVisualState::Recording => (&self.icon_recording, "Entrelinhas — Ditando"),
            TrayVisualState::Meeting => (&self.icon_meeting, "Entrelinhas — Gravando reunião"),
        };
        let _ = self.tray.set_icon(Some(icon.clone()));
        let _ = self.tray.set_tooltip(Some(tooltip));
    }

    pub fn sync_context(&mut self, ctx: TrayMenuContext) {
        if ctx == self.last_ctx {
            return;
        }
        if let Ok((menu, ids)) = build_tray_menu(&ctx) {
            self.tray.set_menu(Some(Box::new(menu)));
            self.ids = ids;
            self.last_ctx = ctx;
        }
    }

    pub fn poll_actions(&self) -> Vec<TrayAction> {
        let mut actions = Vec::new();
        while let Ok(ev) = self.icon_events.try_recv() {
            if matches!(
                ev,
                TrayIconEvent::Click {
                    button: tray_icon::MouseButton::Left,
                    button_state: tray_icon::MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick { .. }
            ) {
                actions.push(TrayAction::OpenMain);
            }
        }
        while let Ok(ev) = self.menu_events.try_recv() {
            if ev.id == self.ids.open {
                actions.push(TrayAction::OpenMain);
            } else if ev.id == self.ids.dictate {
                actions.push(TrayAction::ToggleDictation);
            } else if ev.id == self.ids.memo {
                actions.push(TrayAction::StartMemo);
            } else if ev.id == self.ids.paste_last {
                actions.push(TrayAction::PasteLastTranscript);
            } else if ev.id == self.ids.meeting {
                actions.push(TrayAction::ToggleMeeting);
            } else if ev.id == self.ids.meeting_pause {
                actions.push(TrayAction::ToggleMeetingPause);
            } else if ev.id == self.ids.meeting_bookmark {
                actions.push(TrayAction::BookmarkMeeting);
            } else if ev.id == self.ids.meeting_companion {
                actions.push(TrayAction::OpenCompanion);
            } else if ev.id == self.ids.captions {
                actions.push(TrayAction::ToggleCaptions);
            } else if let Some(uid) = self.ids.mic_items.get(&ev.id) {
                actions.push(TrayAction::SelectMicrophone(uid.clone()));
            } else if let Some(style) = self.ids.indicator_items.get(&ev.id) {
                actions.push(TrayAction::SelectIndicatorStyle(style.clone()));
            } else if let Some(code) = self.ids.language_items.get(&ev.id) {
                actions.push(TrayAction::SelectLanguage(code.clone()));
            } else if ev.id == self.ids.settings {
                actions.push(TrayAction::OpenSettings);
            } else if ev.id == self.ids.quit {
                actions.push(TrayAction::Quit);
            }
        }
        actions
    }
}

fn decode_tray_icon(bytes: &[u8]) -> anyhow::Result<Icon> {
    let img = image::load_from_memory(bytes)
        .context("Failed to decode embedded tray PNG")?
        .into_rgba8();
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h).context("Failed to construct tray_icon::Icon")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_tray_pngs_decode_cleanly() {
        assert!(decode_tray_icon(TRAY_IDLE_PNG).is_ok());
        assert!(decode_tray_icon(TRAY_RECORDING_PNG).is_ok());
        assert!(decode_tray_icon(TRAY_MEETING_PNG).is_ok());
    }

    #[test]
    fn tray_menu_builds_with_dynamic_context() {
        let ctx = TrayMenuContext {
            is_dictating: false,
            is_meeting_recording: true,
            meeting_paused: false,
            meeting_title: Some("Design Review".to_string()),
            has_last_transcript: true,
            mic_selection: "mic-1".to_string(),
            mics: vec![("mic-1".to_string(), "Shure MV7".to_string())],
            indicator_style: "bottomPill".to_string(),
            transcription_language: "de".to_string(),
            primed_languages: vec!["en".to_string(), "de".to_string()],
            captions_running: false,
        };
        let (menu, ids) = build_tray_menu(&ctx).unwrap();
        assert_eq!(menu.items().len(), 19);
        assert_eq!(ids.mic_items.len(), 3);
        assert_eq!(ids.indicator_items.len(), INDICATOR_STYLE_OPTIONS.len());
        assert_eq!(ids.language_items.len(), 3);
    }
}
