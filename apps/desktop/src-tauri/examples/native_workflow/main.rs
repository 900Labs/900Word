//! Exercise the built UI in its system WebView, with generated documents and
//! production IPC. The real choosers are used in the opt-in macOS tests.
use nine_hundred_word_lib::{desktop_builder, handle_run_event};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::{webview::PageLoadEvent, Listener, Manager, State};
use word_core::{Block, Document, Inline, InlineMark, TrackedChange, TrackedChangeKind};

#[cfg(target_os = "macos")]
mod native_dialogs;
#[cfg(target_os = "macos")]
mod native_quit;
#[cfg(target_os = "macos")]
mod native_selection;

#[derive(Clone, Copy)]
enum Workflow {
    Standard {
        preview: bool,
    },
    #[cfg(target_os = "macos")]
    NativeQuit(native_quit::Decision),
    #[cfg(target_os = "macos")]
    NativeDialogs {
        select_file: bool,
    },
}

impl Workflow {
    fn uses_mock_pickers(self) -> bool {
        #[cfg(target_os = "macos")]
        {
            !matches!(self, Self::NativeDialogs { .. })
        }
        #[cfg(not(target_os = "macos"))]
        {
            true
        }
    }
}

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
    let mut args = std::env::args_os().skip(1);
    let option = args
        .next()
        .map(|arg| {
            arg.into_string()
                .map_err(|_| "invalid native workflow flag")
        })
        .transpose()?;
    let workflow = match option.as_deref() {
        None => Workflow::Standard { preview: false },
        #[cfg(target_os = "macos")]
        Some("--preview") => Workflow::Standard { preview: true },
        #[cfg(target_os = "macos")]
        Some("--dialogs-test") => Workflow::NativeDialogs { select_file: false },
        #[cfg(target_os = "macos")]
        Some("--selection-test") => {
            if std::env::var_os("CI").is_some() {
                return Err("the native selection test requires a supervised macOS session".into());
            }
            Workflow::NativeDialogs { select_file: true }
        }
        #[cfg(target_os = "macos")]
        Some("--quit-test") => return native_quit::run_cases(),
        #[cfg(target_os = "macos")]
        Some("--quit-test-child") => {
            let decision = args.next().ok_or("missing quit decision")?;
            let decision = native_quit::Decision::parse(&decision)?;
            let dir = PathBuf::from(args.next().ok_or("missing test directory")?);
            if dir.read_dir()?.next().is_some() {
                return Err("native Quit test directory must be empty".into());
            }
            return run_workflow(&dir, Workflow::NativeQuit(decision));
        }
        #[cfg(not(target_os = "macos"))]
        Some(
            "--preview" | "--dialogs-test" | "--selection-test" | "--quit-test"
            | "--quit-test-child",
        ) => {
            return Err("this native workflow option requires macOS".into());
        }
        Some(flag) => return Err(format!("unknown native workflow option {flag}").into()),
    };
    let dir = tempfile::tempdir()?;
    run_workflow(dir.path(), workflow)
}

fn run_workflow(dir: &Path, workflow: Workflow) -> Result<(), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let measure_idle = std::env::var("WORD_MEASURE_IDLE").as_deref() == Ok("1");
    // Use isolated storage, including the recovery folder, before starting Tauri.
    for key in ["TMPDIR", "TMP", "TEMP"] {
        std::env::set_var(key, dir);
    }
    let mut context = tauri::generate_context!();
    context.config_mut().identifier =
        format!("com.900labs.smoke.{}", uuid::Uuid::new_v4().simple());
    #[cfg(target_os = "macos")]
    let selection_path = matches!(workflow, Workflow::NativeDialogs { select_file: true })
        .then(|| native_selection::target(dir))
        .transpose()?;
    #[cfg(target_os = "macos")]
    let observer_path = selection_path.clone();
    #[cfg(target_os = "macos")]
    let timeout = if selection_path.is_some() {
        if let Some(window) = context
            .config_mut()
            .app
            .windows
            .iter_mut()
            .find(|window| window.label == "main")
        {
            window.title = "900Word generated chooser test".into();
        }
        Duration::from_secs(260)
    } else {
        Duration::from_secs(60)
    };
    #[cfg(not(target_os = "macos"))]
    let timeout = Duration::from_secs(60);
    let (result, receive) = mpsc::channel::<String>();
    let mut app = desktop_builder();
    if workflow.uses_mock_pickers() {
        write_fixtures(dir)?;
        app = app
            .manage(Pickers {
                dir: dir.to_owned(),
                saves: AtomicUsize::new(0),
                opens: AtomicUsize::new(0),
            })
            .plugin(
                tauri::plugin::Builder::<tauri::Wry>::new("dialog")
                    .invoke_handler(tauri::generate_handler![open, save])
                    .build(),
            );
    }
    let app = app
        .setup(move |app| {
            if measure_idle {
                app.listen("probe-idle-start", move |_| {
                    println!(
                        "Ready for idle sample at {} ms",
                        started.elapsed().as_millis()
                    );
                });
                app.listen("probe-idle-end", move |_| {
                    println!(
                        "Idle sample complete at {} ms",
                        started.elapsed().as_millis()
                    );
                });
            }
            let handle = app.handle().clone();
            app.listen("probe-close", move |_| {
                handle.get_webview_window("main").unwrap().close().unwrap();
            });
            let handle = app.handle().clone();
            app.listen("probe-quit", move |_| handle.exit(0));
            #[cfg(target_os = "macos")]
            if let Workflow::NativeQuit(decision) = workflow {
                native_quit::register_handlers(app, decision);
            }
            #[cfg(target_os = "macos")]
            if let Workflow::NativeDialogs { .. } = workflow {
                if let Some(path) = observer_path {
                    native_selection::observe(app.handle().clone(), path);
                } else {
                    native_dialogs::observe(app.handle().clone());
                }
            }
            let handle = app.handle().clone();
            app.listen("probe-result", move |event| {
                let _ = result.send(event.payload().to_owned());
                handle.exit(123);
            });
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(timeout);
                handle.exit(124);
            });
            Ok(())
        })
        .on_page_load(move |view, event| {
            if view.label() == "main" && event.event() == PageLoadEvent::Finished {
                println!("Desktop page load in {} ms", started.elapsed().as_millis());
                if measure_idle {
                    view.eval("window.measureIdle = true;")
                        .expect("enable idle measurement");
                }
                match workflow {
                    Workflow::Standard { preview: true } => view
                        .eval("window.probePrintPreview = true;")
                        .expect("enable preview check"),
                    #[cfg(target_os = "macos")]
                    Workflow::NativeQuit(decision) => view
                        .eval(format!("window.probeNativeQuit = '{}';", decision.name()))
                        .expect("enable AppKit Quit check"),
                    #[cfg(target_os = "macos")]
                    Workflow::NativeDialogs { select_file: false } => view
                        .eval("window.probeNativeDialogs = true;")
                        .expect("enable native chooser check"),
                    #[cfg(target_os = "macos")]
                    Workflow::NativeDialogs { select_file: true } => view
                        .eval("window.probeNativeSelection = true;")
                        .expect("enable positive native chooser check"),
                    Workflow::Standard { preview: false } => {}
                }
                view.eval(include_str!("probe.js"))
                    .expect("launch workflow");
            }
        })
        .build(context)?;
    let exit_code = app.run_return(|handle, event| {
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
    let outcome = match receive.try_recv() {
        Ok(report) => report,
        #[cfg(target_os = "macos")]
        Err(_) if matches!(workflow, Workflow::NativeQuit(_)) && exit_code == 0 => {
            // The supervisor verifies the checkpoint and saved bytes after exit.
            return Ok(());
        }
        Err(_) => {
            return Err(format!("Native workflow timed out or exited early ({exit_code})").into());
        }
    };
    println!("Desktop workflow {outcome}");
    let result: serde_json::Value = serde_json::from_str(&outcome)?;
    if result["ok"] != true {
        return Err("Native workflow failed".into());
    }
    #[cfg(target_os = "macos")]
    if let Workflow::NativeDialogs { .. } = workflow {
        if let Some(path) = selection_path {
            verify_saved_draft(&fs::read(path)?)?;
            println!("Generated ODT decoded with the expected text and bold formatting");
        }
        return Ok(());
    }
    verify_saved_draft(&fs::read(dir.join("draft.odt"))?)?;
    assert!(fs::read(dir.join("output.pdf"))?.starts_with(b"%PDF-"));
    assert!(!dir.join("missing/rejected.odt").exists());
    let review_pdf = fs::read(dir.join("review.pdf"))?;
    assert!(String::from_utf8_lossy(&review_pdf).contains("Generated pending deletion"));
    Ok(())
}

fn write_fixtures(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut unsupported = Document::new_untitled();
    unsupported.sections[0].blocks.push(Block::PageBreak);
    fs::write(
        dir.join("read-only.odt"),
        word_odf::write_odt_bytes(&unsupported)?,
    )?;
    let mut review = Document::new_untitled();
    let Block::Paragraph(para) = &mut review.sections[0].blocks[0] else {
        panic!("missing paragraph")
    };
    let mut deleted = Inline::text("Generated pending deletion");
    deleted.tracked_change = Some(TrackedChange::new(TrackedChangeKind::Deletion));
    para.inlines.push(deleted);
    fs::write(dir.join("review.odt"), word_odf::write_odt_bytes(&review)?)?;
    Ok(())
}

fn verify_saved_draft(bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let doc = word_odf::read_odt_bytes(bytes)?;
    let Block::Paragraph(para) = &doc.sections[0].blocks[0] else {
        panic!("missing paragraph")
    };
    assert_eq!(doc.sections[0].blocks.len(), 1);
    assert_eq!(para.inlines.len(), 1);
    assert_eq!(para.inlines[0].text, "Sample 李明");
    assert!(para.inlines[0].marks.contains(&InlineMark::Bold));
    Ok(())
}
