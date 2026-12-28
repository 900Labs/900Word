use objc2_app_kit::{NSOpenPanel, NSSavePanel, NSWindow};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, WebviewWindow};

#[derive(Clone, Copy)]
pub(super) enum Picker {
    Open,
    Save,
}

impl Picker {
    pub(super) fn class_name(self) -> &'static str {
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
        println!("{name}: awaiting the test window's attached sheet");
        let deadline = Instant::now() + Duration::from_secs(18);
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
    with_visible_picker(window, picker, move |panel| {
        if cancel {
            // SAFETY: This visible panel belongs to our test window. The nil sender
            // invokes Cancel without selecting a file or inspecting the panel's content.
            unsafe { panel.cancel(None) };
        }
    })
    .map(|result| result.is_some())
}

pub(super) fn with_visible_picker<T: Send + 'static>(
    window: &WebviewWindow,
    picker: Picker,
    action: impl FnOnce(&NSSavePanel) -> T + Send + 'static,
) -> Result<Option<T>, String> {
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
            let _ = observed.send(panel.map(action));
        })
        .map_err(|error| error.to_string())?;
    // A cold AppKit file service can occupy the main thread during first use.
    // Wait for this inspection rather than dispatching another Cancel request.
    receive
        .recv_timeout(Duration::from_secs(15))
        .map_err(|error| format!("{} sheet inspection failed: {error}", picker.class_name()))
}
