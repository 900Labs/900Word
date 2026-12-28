//! Opt-in acceptance check for the real Linux GTK file choosers.
#[cfg(not(target_os = "linux"))]
fn main() -> Result<(), &'static str> {
    Err("This check requires Linux and the check-linux-choosers.py driver")
}

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use nine_hundred_word_lib::{desktop_builder, handle_run_event};
    use std::{fs, io, sync::mpsc, thread, time::Duration};
    use tauri::{webview::PageLoadEvent, Listener, Manager};
    use word_core::{Block, InlineMark};

    const TEXT: &str = "Generated GTK chooser draft";
    if tauri::is_dev() || std::env::var("WORD_NATIVE_CHOOSERS_TEST").as_deref() != Ok("1") {
        return Err("Build with tauri/custom-protocol and run check-linux-choosers.py".into());
    }
    let directory = tempfile::tempdir()?;
    for key in ["TMPDIR", "TMP", "TEMP"] {
        std::env::set_var(key, directory.path());
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    let fixture = directory.path().join(format!("chooser-{id}.odt"));
    println!("Chooser fixture {}", serde_json::to_string(&fixture)?);
    let mut context = tauri::generate_context!();
    context.config_mut().identifier = format!("com.900labs.choosercheck.{id}");
    for window in &mut context.config_mut().app.windows {
        if window.label == "main" {
            window.title = "900Word Native Chooser Check".into();
        }
    }

    let (result, receive) = mpsc::channel();
    let app = desktop_builder()
        .setup(move |app| {
            app.listen("chooser-phase", |event| {
                println!("Chooser phase {}", event.payload());
            });
            let handle = app.handle().clone();
            app.listen("chooser-result", move |event| {
                let _ = result.send(event.payload().to_owned());
                handle.exit(123);
            });
            let handle = app.handle().clone();
            thread::spawn(move || {
                for phase in ["cancel-save", "cancel-open", "accept-save", "accept-open"] {
                    let mut line = String::new();
                    if io::stdin().read_line(&mut line).is_err() || line.trim() != phase {
                        handle.exit(124);
                        return;
                    }
                    if let Some(editor) = handle.get_webview_window("main") {
                        let _ = editor.eval(format!("window.completedChooser = '{phase}';"));
                    }
                }
            });
            let handle = app.handle().clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(90));
                handle.exit(124);
            });
            Ok(())
        })
        .on_page_load(|view, event| {
            if view.label() == "main" && event.event() == PageLoadEvent::Finished {
                view.eval(format!("window.chooserDraftText = {TEXT:?};"))
                    .expect("configure the generated draft");
                view.eval(include_str!("probe.js"))
                    .expect("start GTK chooser tests");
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
        .map_err(|_| "GTK chooser check ended early")?;
    println!("Desktop chooser workflow {outcome}");
    if serde_json::from_str::<serde_json::Value>(&outcome)?["ok"] != true {
        return Err("GTK chooser check failed".into());
    }
    let saved = word_odf::read_odt_bytes(&fs::read(fixture)?)?;
    let Some(Block::Paragraph(paragraph)) = saved.sections[0].blocks.first() else {
        return Err("The generated ODT lost its first paragraph".into());
    };
    let text: String = paragraph
        .inlines
        .iter()
        .map(|inline| inline.text.as_str())
        .collect();
    if text != TEXT
        || !paragraph
            .inlines
            .iter()
            .all(|inline| inline.marks.contains(&InlineMark::Bold))
    {
        return Err("The written ODT lost the generated text or bold mark".into());
    }
    println!("Written ODT text and bold mark verified");
    Ok(())
}
