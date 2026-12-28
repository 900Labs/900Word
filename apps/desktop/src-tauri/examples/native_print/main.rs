//! Opt-in desktop test. Only use generated content, never submit a print job.
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod uia;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use nine_hundred_word_lib::{desktop_builder, handle_run_event};
    use std::{sync::mpsc, thread, time::Duration};
    use tauri::{webview::PageLoadEvent, Listener, Manager};

    if tauri::is_dev() {
        return Err("Build the UI and pass --features tauri/custom-protocol".into());
    }
    #[cfg(windows)]
    let automated = match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => false,
        [arg] if arg == "--auto-cancel" => true,
        _ => return Err("Usage: native_print.exe [--auto-cancel]".into()),
    };
    #[cfg(windows)]
    println!("WebView2 runtime {}", tauri::webview_version()?);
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
                app.listen("print-round", move |event| {
                    let _ = ready.send(event.payload().parse::<u8>().ok());
                });
                rounds
            };
            #[cfg(windows)]
            let browser = uia::browser_id(app)?;
            let handle = app.handle().clone();
            thread::spawn(move || {
                #[cfg(windows)]
                let Ok(browser) = browser.recv_timeout(Duration::from_secs(15)) else {
                    eprintln!("No WebView2 browser process");
                    handle.exit(124);
                    return;
                };
                for round in 1..=2 {
                    #[cfg(not(target_os = "macos"))]
                    if rounds.recv_timeout(Duration::from_secs(30)) != Ok(Some(round)) {
                        eprintln!("Missing or out-of-order print request {round}");
                        handle.exit(124);
                        return;
                    }
                    #[cfg(windows)]
                    if let Err(message) = uia::check_sheet(browser, round, automated) {
                        eprintln!("WebView2 print check {round} failed: {message}");
                        handle.exit(124);
                        return;
                    }
                    #[cfg(not(any(windows, target_os = "macos")))]
                    {
                        use std::io::Write;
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
        .on_page_load(move |view, event| {
            if view.label() == "main" && event.event() == PageLoadEvent::Finished {
                if cfg!(target_os = "macos") {
                    view.eval("window.macSheetCheck = true").expect("select macOS");
                }
                #[cfg(windows)]
                view.eval(if automated {
                    "window.windowsCheck = 'uia'"
                } else {
                    "window.windowsCheck = 'manual'"
                }).expect("select Windows print check");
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
