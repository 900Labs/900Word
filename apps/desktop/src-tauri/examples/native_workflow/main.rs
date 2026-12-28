//! Exercise the built UI in its system WebView. Only the native file chooser is
//! replaced, so every path is temporary and the normal application IPC is used.
use nine_hundred_word_lib::{desktop_builder, handle_run_event};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::{webview::PageLoadEvent, Listener, Manager, State};
use word_core::{Block, Document, Inline, InlineMark, TrackedChange, TrackedChangeKind};

struct Pickers {
    dir: PathBuf,
    saves: AtomicUsize,
    opens: AtomicUsize,
}

#[tauri::command]
fn save(pickers: State<'_, Pickers>) -> Option<PathBuf> {
    let path = match pickers.saves.fetch_add(1, Ordering::SeqCst) {
        0 => return None,
        1 => "missing/rejected.odt",
        2 => "draft.odt",
        3 => "output.pdf",
        4 => "review.pdf",
        _ => return None,
    };
    Some(pickers.dir.join(path))
}

#[tauri::command]
fn open(pickers: State<'_, Pickers>) -> PathBuf {
    let file = match pickers.opens.fetch_add(1, Ordering::SeqCst) {
        1 => "read-only.odt",
        3 => "review.odt",
        _ => "draft.odt",
    };
    pickers.dir.join(file)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if tauri::is_dev() {
        return Err("Build the UI and pass --features tauri/custom-protocol".into());
    }
    let preview = cfg!(target_os = "macos") && std::env::args().any(|arg| arg == "--preview");
    let started = Instant::now();
    let dir = tempfile::tempdir()?;
    // Use isolated storage, including the recovery folder, before starting Tauri.
    for key in ["TMPDIR", "TMP", "TEMP"] {
        std::env::set_var(key, dir.path());
    }
    let mut context = tauri::generate_context!();
    context.config_mut().identifier =
        format!("com.900labs.smoke.{}", uuid::Uuid::new_v4().simple());
    let mut unsupported = Document::new_untitled();
    unsupported.sections[0].blocks.push(Block::PageBreak);
    fs::write(
        dir.path().join("read-only.odt"),
        word_odf::write_odt_bytes(&unsupported)?,
    )?;

    let mut review = Document::new_untitled();
    let Block::Paragraph(para) = &mut review.sections[0].blocks[0] else {
        panic!("missing paragraph")
    };
    let mut deleted = Inline::text("Generated pending deletion");
    deleted.tracked_change = Some(TrackedChange::new(TrackedChangeKind::Deletion));
    para.inlines.push(deleted);
    fs::write(
        dir.path().join("review.odt"),
        word_odf::write_odt_bytes(&review)?,
    )?;

    let (result, receive) = mpsc::channel::<String>();
    let app = desktop_builder()
        .manage(Pickers {
            dir: dir.path().to_owned(),
            saves: AtomicUsize::new(0),
            opens: AtomicUsize::new(0),
        })
        .plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("dialog")
                .invoke_handler(tauri::generate_handler![open, save])
                .build(),
        )
        .setup(move |app| {
            let handle = app.handle().clone();
            app.listen("probe-close", move |_| {
                handle.get_webview_window("main").unwrap().close().unwrap();
            });
            let handle = app.handle().clone();
            app.listen("probe-quit", move |_| handle.exit(0));
            let handle = app.handle().clone();
            app.listen("probe-result", move |event| {
                let _ = result.send(event.payload().to_owned());
                handle.exit(123);
            });
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(60));
                handle.exit(124);
            });
            Ok(())
        })
        .on_page_load(move |view, event| {
            if view.label() == "main" && event.event() == PageLoadEvent::Finished {
                println!("Desktop page load in {} ms", started.elapsed().as_millis());
                if preview {
                    view.eval("window.probePrintPreview = true;")
                        .expect("enable preview check");
                }
                view.eval(include_str!("probe.js"))
                    .expect("launch workflow");
            }
        })
        .build(context)?;
    app.run_return(|handle, event| {
        if !matches!(
            &event,
            tauri::RunEvent::ExitRequested {
                code: Some(123 | 124),
                ..
            }
        ) {
            handle_run_event(handle, event);
        }
    });
    let outcome = receive
        .try_recv()
        .map_err(|_| "Native workflow timed out or exited early")?;
    println!("Desktop workflow {outcome}");
    let result: serde_json::Value = serde_json::from_str(&outcome)?;
    if result["ok"] != true {
        return Err("Native workflow failed".into());
    }
    let doc = word_odf::read_odt_bytes(&fs::read(dir.path().join("draft.odt"))?)?;
    let Block::Paragraph(para) = &doc.sections[0].blocks[0] else {
        panic!("missing paragraph")
    };
    assert_eq!(para.inlines[0].text, "Sample 李明");
    assert!(para.inlines[0].marks.contains(&InlineMark::Bold));
    assert!(fs::read(dir.path().join("output.pdf"))?.starts_with(b"%PDF-"));
    assert!(!dir.path().join("missing/rejected.odt").exists());
    let review_pdf = fs::read(dir.path().join("review.pdf"))?;
    assert!(String::from_utf8_lossy(&review_pdf).contains("Generated pending deletion"));
    Ok(())
}
