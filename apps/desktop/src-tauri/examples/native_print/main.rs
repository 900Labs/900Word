//! Opt-in desktop test. Only use generated content, never submit a print job.
#[cfg(target_os = "macos")]
mod macos;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use nine_hundred_word_lib::{desktop_builder, handle_run_event};
    use std::{sync::mpsc, thread, time::Duration};
    use tauri::{webview::PageLoadEvent, Listener, Manager};

    if tauri::is_dev() {
        return Err("Build the UI and pass --features tauri/custom-protocol".into());
    }
    let dir = tempfile::tempdir()?;
    for key in ["TMPDIR", "TMP", "TEMP"] {
        std::env::set_var(key, dir.path());
    }
    let mut context = tauri::generate_context!();
    context.config_mut().identifier =
        format!("com.900labs.printcheck.{}", uuid::Uuid::new_v4().simple());
    let (result, receive) = mpsc::channel::<String>();
    let app = desktop_builder()
        .setup(move |app| {
            let handle = app.handle().clone();
            app.listen("print-result", move |event| {
                let _ = result.send(event.payload().to_owned());
                handle.exit(123);
            });
            #[cfg(not(target_os = "macos"))]
            let rounds = {
                let (ready, rounds) = mpsc::channel();
                app.listen("print-round", move |_| { let _ = ready.send(()); });
                rounds
            };
            let handle = app.handle().clone();
            thread::spawn(move || {
                for round in 1..=2 {
                    #[cfg(not(target_os = "macos"))]
                    {
                        use std::io::Write;
                        if rounds.recv_timeout(Duration::from_secs(30)).is_err() {
                            handle.exit(124);
                            return;
                        }
                        println!("Check sheet {round}: cancel the print dialog, then press Enter in this terminal");
                        let _ = std::io::stdout().flush();
                        if !matches!(std::io::stdin().read_line(&mut String::new()), Ok(n) if n > 0) {
                            handle.exit(124);
                            return;
                        }
                    }
                    #[cfg(target_os = "macos")]
                    if let Err(message) = macos::cancel_preview(&handle, round) {
                        eprintln!("Print check {round} failed: {message}");
                        handle.exit(124);
                        return;
                    }
                    if let Some(editor) = handle.get_webview_window("main") {
                        let _ = editor.eval(format!("window.cancelledSheet = {round}"));
                    }
                }
                thread::sleep(Duration::from_secs(8));
                handle.exit(124);
            });
            Ok(())
        })
        .on_page_load(|view, event| {
            if view.label() == "main" && event.event() == PageLoadEvent::Finished {
                if cfg!(target_os = "macos") {
                    view.eval("window.macSheetCheck = true").expect("select macOS");
                }
                view.eval(include_str!("probe.js"))
                    .expect("start print test");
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
    let outcome = receive.try_recv().map_err(|_| "Print check ended early")?;
    println!("Desktop print workflow {outcome}");
    if serde_json::from_str::<serde_json::Value>(&outcome)?["ok"] != true {
        return Err("Print check failed".into());
    }
    Ok(())
}
