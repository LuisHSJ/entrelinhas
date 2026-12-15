//! The subtitle bar: a transparent, always-on-top window at the bottom of the screen that
//! shows the live subtitles (`assets/captions.html`). It always opens centred and resting on
//! the taskbar; it can be dragged and resized from its sides, and its width is remembered.

use std::sync::Arc;

use serde_json::Value;
use tao::dpi::LogicalSize;
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{ResizeDirection, Window, WindowBuilder};
use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

use crate::app_state::AppState;
use crate::ui::bridge::is_allowed_origin;
use crate::ui::windows::{GuiEvent, accept_webui_ipc_origin};
use crate::win32::window_chrome::{monitor_work_area_for_hwnd, set_topmost_noactivate};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, SetWindowPos, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER,
};

pub const CAPTIONS_HTML: &[u8] = include_bytes!("../../assets/captions.html");

pub struct CaptionsWindow {
    pub window: Window,
    pub webview: WebView,
    pub visible: bool,
    /// The last state sent, sent again once the page has loaded.
    pub last: Option<Value>,
    /// The bar's height for the current text size, in logical pixels.
    height: f64,
}

/// The bar's height for a text size: two lines and the padding around them.
pub fn bar_height(text_size: u32) -> f64 {
    let line = (text_size as f64 * 1.35).round();
    line * 2.0 + 30.0
}

pub fn create(
    elwt: &EventLoopWindowTarget<GuiEvent>,
    web_ctx: &mut WebContext,
    state: Arc<AppState>,
    proxy: EventLoopProxy<GuiEvent>,
) -> anyhow::Result<CaptionsWindow> {
    let settings = state.settings.snapshot();
    let width = settings.captions_width.unwrap_or(900).clamp(320, 3000) as f64;
    let height = bar_height(settings.captions_text_size);
    let window = WindowBuilder::new()
        .with_title("Entrelinhas — Legendas")
        .with_decorations(false)
        .with_undecorated_shadow(false)
        .with_transparent(true)
        .with_always_on_top(true)
        .with_skip_taskbar(true)
        .with_visible(false)
        .with_inner_size(LogicalSize::new(width, height))
        .with_min_inner_size(LogicalSize::new(320.0, 60.0))
        .build(elwt)?;

    let hwnd = window.hwnd();
    dock(&window, height);
    set_topmost_noactivate(hwnd);

    let ipc_state = Arc::clone(&state);
    let webview = crate::ui::windows::offline_browser(WebViewBuilder::new_with_web_context(web_ctx))
        .with_https_scheme(true)
        .with_custom_protocol("entrelinhas".into(), |_id, req| {
            crate::ui::windows::serve_custom_protocol(req.uri().path())
        })
        .with_transparent(true)
        .with_background_color((0, 0, 0, 0))
        .with_ipc_handler(move |req| {
            let source = req.uri().to_string();
            handle_ipc(&ipc_state, &proxy, &source, req.body());
        })
        .with_navigation_handler(move |url| is_allowed_origin(&url, None))
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_url("https://entrelinhas.localhost/captions.html")
        .build(&window)?;

    Ok(CaptionsWindow { window, webview, visible: false, last: None, height })
}

/// The window's rectangle on screen, in physical pixels.
fn frame(window: &Window) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(HWND(window.hwnd() as _), &mut r) }.ok()?;
    Some(r)
}

/// Moves and sizes the window in physical pixels. Done with Win32 directly: tao's outer
/// position for a frameless window is off by its invisible resize border.
fn place(window: &Window, x: i32, y: i32, w: i32, h: i32) {
    let _ = unsafe {
        SetWindowPos(
            HWND(window.hwnd() as _),
            None,
            x,
            y,
            w,
            h,
            SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE,
        )
    };
}

/// Centred on the screen, its bottom edge on the taskbar. The bar always opens here; a drag
/// moves it only until it is closed.
fn dock(window: &Window, height: f64) {
    let Some(wa) = monitor_work_area_for_hwnd(window.hwnd()) else { return };
    let Some(r) = frame(window) else { return };
    let s = wa.scale;
    let (work_x, work_y) = ((wa.work_x * s).round() as i32, (wa.work_y * s).round() as i32);
    let (work_w, work_h) = ((wa.work_w * s).round() as i32, (wa.work_h * s).round() as i32);
    let w = (r.right - r.left).min(work_w - (32.0 * s).round() as i32);
    let h = (height * s).round() as i32;
    place(window, work_x + (work_w - w) / 2, work_y + work_h - h, w, h);
}

impl CaptionsWindow {
    pub fn update(&mut self, payload: Value) {
        let script = format!("window.__captions && window.__captions({payload})");
        let _ = self.webview.evaluate_script(&script);
        // Taller or shorter with the text size, growing upwards: the bottom edge stays put.
        if let Some(size) = payload.get("textSize").and_then(Value::as_u64) {
            let h = (bar_height(size as u32) * self.window.scale_factor()).round() as i32;
            if let Some(r) = frame(&self.window) {
                if r.bottom - r.top != h {
                    place(&self.window, r.left, r.bottom - h, r.right - r.left, h);
                }
            }
            self.height = bar_height(size as u32);
        }
        self.last = Some(payload);
    }

    pub fn set_visible(&mut self, visible: bool) {
        if visible && !self.visible {
            dock(&self.window, self.height);
        }
        self.visible = visible;
        self.window.set_visible(visible);
        if visible {
            set_topmost_noactivate(self.window.hwnd());
        }
    }

    /// Drags the bar (blocks until the mouse is released). Not remembered: it opens docked.
    pub fn drag(&self) {
        let _ = self.window.drag_window();
    }

    pub fn resize(&self, state: &AppState, east: bool) {
        let dir = if east { ResizeDirection::East } else { ResizeDirection::West };
        let _ = self.window.drag_resize_window(dir);
        // The width is kept for next time.
        let scale = self.window.scale_factor();
        let width = self.window.inner_size().to_logical::<f64>(scale).width.round() as u32;
        state.save_captions_bar_width(width);
    }
}

fn handle_ipc(state: &Arc<AppState>, proxy: &EventLoopProxy<GuiEvent>, source: &str, body: &str) {
    if !accept_webui_ipc_origin(source, None) {
        return;
    }
    let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
    match msg.get("action").and_then(Value::as_str).unwrap_or("") {
        "ready" => {
            let _ = proxy.send_event(GuiEvent::Custom("captions:ready".into()));
        }
        "drag" => {
            let _ = proxy.send_event(GuiEvent::Custom("captions:drag".into()));
        }
        "resizeEast" => {
            let _ = proxy.send_event(GuiEvent::Custom("captions:resize:e".into()));
        }
        "resizeWest" => {
            let _ = proxy.send_event(GuiEvent::Custom("captions:resize:w".into()));
        }
        "close" => {
            let st = Arc::clone(state);
            state.tokio_rt.spawn_blocking(move || st.stop_captions());
        }
        "bigger" | "smaller" => {
            let now = state.settings.snapshot().captions_text_size;
            let next = if msg["action"] == "bigger" { now + 2 } else { now.saturating_sub(2) };
            let _ = state.set_captions_text_size(next);
        }
        "restart" => {
            let st = Arc::clone(state);
            state.tokio_rt.spawn_blocking(move || {
                let _ = st.start_captions();
            });
        }
        _ => {}
    }
}
