use objc2_app_kit::{NSOpenPanel, NSSavePanel, NSWindow};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, WebviewWindow};

#[derive(Clone, Copy)]
enum Picker {
    Open,
    Save,
}

impl Picker {
    fn class_name(self) -> &'static str {
        match self {
            Self::Open => "NSOpenPanel",
            Self::Save => "NSSavePanel",
        }
    }
}

pub(super) fn observe(app: AppHandle) {
    thread::spawn(move || {
        if let Err(error) = cancel_choosers(&app) {
            eprintln!("Native file chooser check failed: {error}");
            app.exit(124);
        }
    });
}

fn cancel_choosers(app: &AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or("test window is missing")?;
    for picker in [Picker::Open, Picker::Save] {
        let name = picker.class_name();
        let deadline = Instant::now() + Duration::from_secs(15);
        while !inspect_sheet(&window, picker, true)? {
            if Instant::now() > deadline {
                return Err(format!("no visible {name} attached to the test window"));
            }
            thread::sleep(Duration::from_millis(100));
        }
        while inspect_sheet(&window, picker, false)? {
            if Instant::now() > deadline {
                return Err(format!("{name} stayed visible after Cancel"));
            }
            thread::sleep(Duration::from_millis(50));
        }
        println!("{name}: visible sheet confirmed and Cancel dismissed it");
        window
            .eval(format!("window.probeCanceledPicker = '{name}';"))
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn inspect_sheet(window: &WebviewWindow, picker: Picker, cancel: bool) -> Result<bool, String> {
    let (observed, receive) = mpsc::channel();
    window
        .with_webview(move |webview| {
            // SAFETY: Tauri supplies the live NSWindow of the test WebView on the main thread.
            let owner = unsafe { webview.ns_window().cast::<NSWindow>().as_ref() };
            let sheet = owner.and_then(NSWindow::attachedSheet);
            let panel = sheet
                .as_deref()
                .filter(|sheet| sheet.isVisible())
                .and_then(|sheet| sheet.downcast_ref::<NSSavePanel>())
                .filter(|panel| {
                    panel.downcast_ref::<NSOpenPanel>().is_some() == matches!(picker, Picker::Open)
                });
            if let Some(panel) = panel.filter(|_| cancel) {
                // SAFETY: This visible panel belongs to our test window. The nil sender
                // invokes Cancel without selecting a file or inspecting the panel's content.
                unsafe { panel.cancel(None) };
            }
            let _ = observed.send(panel.is_some());
        })
        .map_err(|error| error.to_string())?;
    receive
        .recv_timeout(Duration::from_secs(3))
        .map_err(|_| "timed out checking the test window's attached sheet".into())
}
