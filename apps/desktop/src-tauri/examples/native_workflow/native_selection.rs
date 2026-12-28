use super::native_dialogs::{with_visible_picker, Picker};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, DefinedClass, MainThreadOnly};
use objc2_app_kit::NSOpenSavePanelDelegate;
use objc2_foundation::{NSError, NSObject, NSObjectProtocol, NSString, NSURL};
use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

struct GeneratedPath {
    path: PathBuf,
    picker: Picker,
    approved: Arc<AtomicBool>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements. This delegate and its
    // panel are only accessed on AppKit's main thread.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = GeneratedPath]
    struct SelectionDelegate;

    unsafe impl NSObjectProtocol for SelectionDelegate {}

    unsafe impl NSOpenSavePanelDelegate for SelectionDelegate {
        #[unsafe(method(panel:validateURL:error:))]
        fn validate_generated_url(
            &self,
            _panel: &AnyObject,
            url: &NSURL,
            error: *mut *mut NSError,
        ) -> bool {
            let generated = self.ivars();
            let allowed = url.isFileURL()
                && url
                    .path()
                    .is_some_and(|path| Path::new(&path.to_string()) == generated.path)
                && match generated.picker {
                    Picker::Save => {
                        matches!(std::fs::symlink_metadata(&generated.path), Err(error) if error.kind() == io::ErrorKind::NotFound)
                    }
                    Picker::Open => {
                        std::fs::symlink_metadata(&generated.path).is_ok_and(|meta| meta.is_file())
                    }
                };
            if allowed {
                generated.approved.store(true, Ordering::Release);
                true
            } else {
                // SAFETY: AppKit supplies a nullable NSError ** output pointer.
                if let Some(slot) = unsafe { error.as_mut() } {
                    // SAFETY: The NSError domain is a valid NSString and user info is nil.
                    let problem = unsafe {
                        NSError::errorWithDomain_code_userInfo(
                            &NSString::from_str("900Word generated chooser path required"),
                            1,
                            None,
                        )
                    };
                    *slot = Retained::autorelease_ptr(problem);
                }
                false
            }
        }
    }
);

thread_local! {
    // AppKit maintains a weak delegate reference. Keep one delegate alive for
    // each verified sheet until it closes and the next sheet is configured.
    static ACTIVE: RefCell<Option<Retained<SelectionDelegate>>> = const { RefCell::new(None) };
}

pub(super) fn target(dir: &Path) -> io::Result<PathBuf> {
    let location = dir.canonicalize()?.join("native-chooser");
    std::fs::create_dir(&location)?;
    Ok(location.join("Untitled Document.odt"))
}

pub(super) fn observe(app: AppHandle, path: PathBuf) {
    thread::spawn(move || {
        if let Err(error) = guide_selection(&app, &path) {
            eprintln!("Native file chooser selection failed: {error}");
            app.exit(124);
        }
    });
}

fn guide_selection(app: &AppHandle, path: &Path) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or("test window is missing")?;
    let directory = path
        .parent()
        .and_then(Path::to_str)
        .ok_or("test directory must be UTF-8")?;
    for (picker, action) in [(Picker::Save, "Save"), (Picker::Open, "Open")] {
        let name = picker.class_name();
        let deadline = Instant::now() + Duration::from_secs(120);
        let approved = Arc::new(AtomicBool::new(false));
        loop {
            let directory = directory.to_owned();
            let generated = GeneratedPath {
                path: path.to_owned(),
                picker,
                approved: Arc::clone(&approved),
            };
            if with_visible_picker(&window, picker, move |panel| {
                // SAFETY: This is the visible native sheet of the test app. Keep
                // the test delegate alive and preserve any preexisting delegate.
                if unsafe { panel.delegate() }.is_some() {
                    return Err("test sheet already has a delegate");
                }
                let delegate = SelectionDelegate::alloc(panel.mtm()).set_ivars(generated);
                // SAFETY: The NSObject subclass has a standard initializer.
                let delegate: Retained<SelectionDelegate> =
                    unsafe { msg_send![super(delegate), init] };
                unsafe { panel.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
                ACTIVE.with_borrow_mut(|active| *active = Some(delegate));
                let folder =
                    NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&directory), true);
                panel.setDirectoryURL(Some(&folder));
                Ok(())
            })?
            .transpose()?
            .is_some()
            {
                break;
            }
            if Instant::now() > deadline {
                return Err(format!("no visible {name} attached to the test window"));
            }
            thread::sleep(Duration::from_millis(100));
        }

        // AppKit can restore its last folder after the sheet becomes visible.
        // Confirm the displayed folder even if setDirectoryURL succeeded.
        println!("{name}: verify the folder or use Shift-Command-G to go to {directory}");
        match picker {
            Picker::Save => println!("Leave Untitled Document.odt as entered and click Save."),
            Picker::Open => println!("Select Untitled Document.odt and click Open."),
        }

        while with_visible_picker(&window, picker, |_| ())?.is_some() {
            if Instant::now() > deadline {
                return Err(format!("{name} stayed open"));
            }
            thread::sleep(Duration::from_millis(100));
        }
        if !approved.load(Ordering::Acquire) {
            return Err(format!(
                "{name} closed without approving the exact generated path"
            ));
        }
        println!("{name}: visible sheet accepted the exact generated path");
        window
            .eval(format!(
                "window.probeSelectedPicker = '{}';",
                action.to_ascii_lowercase()
            ))
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}
