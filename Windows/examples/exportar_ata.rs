//! Writes a made-up meeting as PDF, Word and Markdown, through the app's own code, to see how the
//! files look. Nothing of the app's data is read; no window shows.
//!   exportar_ata <output folder>

use std::path::PathBuf;
use std::sync::mpsc;

use entrelinhas::meetings::export::{self, Document, ExportOptions, docx, html};
use entrelinhas::ui::pdf::{PdfJob, PdfRequest};
use entrelinhas::ui::windows::GuiEvent;
use tao::event::{Event, StartCause};
use tao::event_loop::{ControlFlow, EventLoopBuilder};

fn main() -> anyhow::Result<()> {
    let out = PathBuf::from(std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("exportar_ata <folder>"))?);
    std::fs::create_dir_all(&out)?;
    let out = out.canonicalize()?;
    // WebView2 wants a plain path, not "\\?\C:\...".
    let out = PathBuf::from(out.to_string_lossy().trim_start_matches(r"\\?\"));

    let mut pages = Vec::new();
    for (name, all) in [("ata", false), ("completa", true)] {
        let mut meeting = export::sample();
        if all {
            // Long enough to see how pages break.
            let said = meeting.transcript_md.clone().unwrap_or_default();
            meeting.transcript_md = Some(vec![said; 12].join("\n\n"));
        }
        let options = ExportOptions { transcript: all, notes: all, user_name: Some("Rafael Moura".into()) };
        let doc = Document::new(&meeting, &options);
        std::fs::write(out.join(format!("{name}.md")), export::render_markdown(&doc))?;
        std::fs::write(out.join(format!("{name}.docx")), docx::render(&doc)?)?;
        let page = html::render(&doc);
        std::fs::write(out.join(format!("{name}.html")), &page)?;
        pages.push((out.join(format!("{name}.pdf")), page));
    }

    let event_loop = EventLoopBuilder::<GuiEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let profile = tempfile::tempdir()?;
    let mut context = wry::WebContext::new(Some(profile.path().to_path_buf()));
    let (done, answers) = mpsc::channel();
    let mut job: Option<PdfJob> = None;
    let mut next = 0u64;
    event_loop.run(move |event, elwt, flow| {
        *flow = ControlFlow::Wait;
        let start = match &event {
            Event::NewEvents(StartCause::Init) => true,
            Event::UserEvent(GuiEvent::Custom(c)) if c.starts_with("pdf:loaded:") => {
                if let Some(job) = &job {
                    job.print(proxy.clone());
                }
                false
            }
            Event::UserEvent(GuiEvent::Custom(c)) if c.starts_with("pdf:done:") => {
                println!("{:?}", answers.try_recv());
                job = None;
                true
            }
            _ => false,
        };
        if !start {
            return;
        }
        let Some((path, html)) = pages.pop() else {
            *flow = ControlFlow::Exit;
            return;
        };
        next += 1;
        println!("{}", path.display());
        let request = PdfRequest { html, path, done: done.clone() };
        job = Some(PdfJob::start(elwt, &mut context, proxy.clone(), request, next).expect("open the page"));
    });
}
