//! Saves a page as a PDF, with the same WebView2 that draws the app: a window nobody sees opens
//! the page, prints it to the file and closes.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

use tao::dpi::LogicalSize;
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::WindowBuilderExtWindows;
use tao::window::{Window, WindowBuilder};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2_2, ICoreWebView2_7, ICoreWebView2Environment6,
};
use webview2_com::PrintToPdfCompletedHandler;
use webview2_core::{HSTRING, Interface};
use wry::http::Response;
use wry::{PageLoadEvent, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

use crate::ui::windows::{GuiEvent, offline_browser};

/// What the bridge asks for. The answer goes back through `done`; dropping it is an error too.
#[derive(Debug, Clone)]
pub struct PdfRequest {
    pub html: String,
    pub path: PathBuf,
    pub done: Sender<Result<(), String>>,
}

const URL: &str = "https://entrelinhas.localhost/pdf";
/// A4 and the page's own margins, in inches.
const A4: (f64, f64) = (8.27, 11.69);

pub struct PdfJob {
    // The webview goes before the window it lives in.
    webview: WebView,
    _window: Window,
    path: PathBuf,
    done: Sender<Result<(), String>>,
    id: u64,
}

impl PdfJob {
    /// Opens the page. `pdf:loaded:<id>` comes through the event loop when it can be printed.
    pub fn start(
        elwt: &EventLoopWindowTarget<GuiEvent>,
        web_ctx: &mut WebContext,
        proxy: EventLoopProxy<GuiEvent>,
        request: PdfRequest,
        id: u64,
    ) -> anyhow::Result<Self> {
        let window = WindowBuilder::new()
            .with_title("Entrelinhas — PDF")
            .with_visible(false)
            .with_skip_taskbar(true)
            .with_inner_size(LogicalSize::new(800.0, 1100.0))
            .build(elwt)?;
        let page = request.html.into_bytes();
        let webview = offline_browser(WebViewBuilder::new_with_web_context(web_ctx))
            .with_https_scheme(true)
            .with_custom_protocol("entrelinhas".into(), move |_id, _req| {
                Response::builder()
                    .header("Content-Type", "text/html; charset=utf-8")
                    .body(Cow::Owned(page.clone()))
                    .unwrap_or_else(|_| Response::new(Cow::Borrowed(b"" as &[u8])))
            })
            .with_navigation_handler(|url| url == URL)
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_on_page_load_handler(move |event, _url| {
                if matches!(event, PageLoadEvent::Finished) {
                    let _ = proxy.send_event(GuiEvent::Custom(format!("pdf:loaded:{id}")));
                }
            })
            .with_url(URL)
            .build(&window)?;
        Ok(Self { webview, _window: window, path: request.path, done: request.done, id })
    }

    pub fn is(&self, id: &str) -> bool {
        id.parse() == Ok(self.id)
    }

    /// Prints the loaded page. `pdf:done:<id>` comes when the file is written (or could not be).
    pub fn print(&self, proxy: EventLoopProxy<GuiEvent>) {
        let (done, id) = (self.done.clone(), self.id);
        let finished = PrintToPdfCompletedHandler::create(Box::new(move |result, ok| {
            let answer = match result {
                Ok(()) if ok => Ok(()),
                Ok(()) => Err("o arquivo não pôde ser gravado".to_string()),
                Err(e) => Err(e.message()),
            };
            let _ = done.send(answer);
            let _ = proxy.send_event(GuiEvent::Custom(format!("pdf:done:{id}")));
            Ok(())
        }));
        if let Err(e) = print(&self.webview, &self.path, &finished) {
            let _ = self.done.send(Err(e.message()));
        }
    }
}

fn print(
    webview: &WebView,
    path: &Path,
    finished: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2PrintToPdfCompletedHandler,
) -> webview2_core::Result<()> {
    unsafe {
        let core = webview.controller().CoreWebView2()?;
        let environment: ICoreWebView2Environment6 = core.cast::<ICoreWebView2_2>()?.Environment()?.cast()?;
        let settings = environment.CreatePrintSettings()?;
        settings.SetPageWidth(A4.0)?;
        settings.SetPageHeight(A4.1)?;
        settings.SetShouldPrintBackgrounds(true)?;
        settings.SetShouldPrintHeaderAndFooter(false)?;
        core.cast::<ICoreWebView2_7>()?.PrintToPdf(&HSTRING::from(path), &settings, finished)
    }
}
