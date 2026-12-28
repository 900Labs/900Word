//! Keep generated HTML out of the editor document. On macOS Tauri redirects
//! window.print() to the whole WebView, so the printable page needs its own view.
use super::{prepare_print_html, AppState};
#[cfg(target_os = "macos")]
pub(super) use preview::close;
use tauri::{Builder, State, WebviewWindow, Wry};

#[cfg(windows)]
mod windows_shortcut;

pub(super) fn configure(builder: Builder<Wry>) -> Builder<Wry> {
    #[cfg(target_os = "macos")]
    let builder = preview::configure(builder);
    #[cfg(windows)]
    let builder = builder.plugin(windows_shortcut::plugin());
    builder
}

/// Return HTML only on platforms where the browser can print an isolated frame.
#[tauri::command]
pub(super) async fn print_document(
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    if window.label() != "main" {
        return Err("Print is only available in the editor.".into());
    }
    let html = prepare_print_html(state)?;
    #[cfg(target_os = "macos")]
    {
        use tauri::Manager;
        preview::open(window.app_handle(), html).await?;
        Ok(None)
    }
    #[cfg(not(target_os = "macos"))]
    Ok(Some(html))
}

#[cfg(target_os = "macos")]
mod preview {
    use objc2::{define_class, rc::Retained, sel, ClassType, MainThreadOnly};
    use objc2_app_kit::{NSPrintInfo, NSPrintOperation};
    use objc2_foundation::{NSObject, NSObjectProtocol};
    use objc2_web_kit::WKWebView;
    use std::time::Duration;
    use std::{
        cell::RefCell,
        ffi::c_void,
        sync::{mpsc, Mutex},
    };
    use tauri::{
        http::Response,
        webview::{NewWindowResponse, PageLoadEvent},
        AppHandle, Builder, Manager, WebviewUrl, WebviewWindowBuilder, Wry,
    };

    const LABEL: &str = "print-preview";
    // Give each one-use response its own URL. A late request from a destroyed
    // preview must never consume the next draft's HTML.
    struct Page {
        url: String,
        html: Option<String>,
    }

    #[derive(Default)]
    struct PendingPage(Mutex<Option<Page>>);

    impl PendingPage {
        fn reserve(&self, html: String) -> Result<String, &'static str> {
            let mut slot = self.0.lock().map_err(|_| "print unavailable")?;
            if slot.is_some() {
                return Err("print preview already open");
            }
            let url = format!("wordprint://localhost/page/{}", uuid::Uuid::new_v4());
            *slot = Some(Page {
                url: url.clone(),
                html: Some(html),
            });
            Ok(url)
        }

        fn serve(&self, requested: &str) -> Option<String> {
            let mut slot = self.0.lock().ok()?;
            slot.as_mut()
                .filter(|page| page.url == requested)?
                .html
                .take()
        }

        fn finish(&self, url: &str) -> bool {
            let Ok(mut slot) = self.0.lock() else {
                return false;
            };
            slot.take_if(|page| page.url == url)
                .is_some_and(|page| page.html.is_none())
        }
    }

    pub(super) fn configure(builder: Builder<Wry>) -> Builder<Wry> {
        builder.manage(PendingPage::default()).register_uri_scheme_protocol(
            "wordprint",
            |ctx, request| {
                let page = if ctx.webview_label() == LABEL {
                    ctx.app_handle().state::<PendingPage>().serve(&request.uri().to_string())
                } else {
                    None
                };
                Response::builder()
                    .status(if page.is_some() { 200 } else { 404 })
                    .header("Content-Type", "text/html; charset=utf-8")
                    .header("Cache-Control", "no-store")
                    .header("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'")
                    .body(page.unwrap_or_default().into_bytes())
                    .expect("static print response headers")
            },
        )
    }

    pub(crate) fn close(app: &AppHandle) {
        if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.destroy();
        }
    }

    // One sheet per editor. AppKit invokes completion on the main thread.
    // Remember the actual operation and window, never look up a recycled label.
    struct ActiveSheet {
        operation: Retained<NSPrintOperation>,
        window: tauri::WebviewWindow,
        url: String,
    }

    thread_local! {
        static ACTIVE: RefCell<Option<ActiveSheet>> = const { RefCell::new(None) };
    }

    define_class!(
        // SAFETY: NSObject has no subclassing requirements. This delegate
        // uses only a class method, so it outlives every print operation.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        struct WordPrintDelegate;

        impl WordPrintDelegate {
            // SAFETY: Signature specified by NSPrintOperation.h for didRunSelector.
            #[unsafe(method(printOperationDidRun:success:contextInfo:))]
            fn finished(operation: &NSPrintOperation, _success: bool, _context: *mut c_void) {
                let active = ACTIVE.with_borrow_mut(|current| {
                    current.take_if(|sheet| std::ptr::eq(&*sheet.operation, operation))
                });
                if let Some(ActiveSheet {window, ..}) = active {
                    // Both cancellation and completion dispose of the one-use page.
                    // Queue destruction outside AppKit's callback.
                    tauri::async_runtime::spawn(async move {
                        let _ = window.destroy();
                    });
                }
            }
        }
    );

    fn start_sheet(
        native: tauri::webview::PlatformWebview,
        window: tauri::WebviewWindow,
        url: String,
    ) -> Result<(), &'static str> {
        // SAFETY: Tauri supplies this live WKWebView on the main thread only
        // during with_webview. We do not retain the borrowed pointer.
        let web =
            unsafe { native.inner().cast::<WKWebView>().as_ref() }.ok_or("print unavailable")?;
        if !web.respondsToSelector(sel!(printOperationWithPrintInfo:)) {
            return Err("print unavailable");
        }
        let parent = web.window().ok_or("print unavailable")?;
        if ACTIVE.with_borrow(Option::is_some) || parent.attachedSheet().is_some() {
            return Err("print preview already open");
        }
        // SAFETY: The method is available on this WKWebView, and AppKit copies
        // the print settings. Leave the user's shared print settings untouched.
        let operation = unsafe { web.printOperationWithPrintInfo(&NSPrintInfo::sharedPrintInfo()) };
        operation.setShowsPrintPanel(true);
        operation.setCanSpawnSeparateThread(true);
        ACTIVE.set(Some(ActiveSheet {
            operation: operation.clone(),
            window,
            url,
        }));
        // SAFETY: The class implements the exact completion selector above.
        // No raw context or short-lived delegate is handed to AppKit.
        unsafe {
            operation.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
                &parent,
                Some(WordPrintDelegate::class().as_ref()),
                Some(sel!(printOperationDidRun:success:contextInfo:)),
                std::ptr::null_mut(),
            );
        }
        Ok(())
    }

    pub(super) async fn open(app: &AppHandle, html: String) -> Result<(), String> {
        if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.set_focus();
            return Err("print preview already open".into());
        }
        let pending = app.state::<PendingPage>();
        let url = pending.reserve(html)?;
        let navigation_url = url.clone();
        let load_url = url.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        let first_navigation = std::sync::atomic::AtomicBool::new(true);
        let preview = WebviewWindowBuilder::new(
            app,
            LABEL,
            WebviewUrl::CustomProtocol(url.parse().expect("static print URL and UUID")),
        )
        .title("900Word")
        .incognito(true)
        .on_navigation(move |url| {
            url.as_str() == navigation_url
                && first_navigation.swap(false, std::sync::atomic::Ordering::AcqRel)
        })
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_page_load(move |_, event| {
            // Only signal readiness. A late callback after timeout cannot start a sheet.
            if event.event() == PageLoadEvent::Finished && event.url().as_str() == load_url {
                let _ = sender.try_send(());
            }
        })
        .build();
        let Ok(window) = preview else {
            pending.finish(&url);
            return Err("print unavailable".into());
        };
        let close_url = url.clone();
        window.on_window_event(move |event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                ACTIVE.with_borrow_mut(|current| current.take_if(|sheet| sheet.url == close_url));
            }
        });
        let loaded = tauri::async_runtime::spawn_blocking(move || {
            receiver.recv_timeout(Duration::from_secs(15)).is_ok()
        })
        .await
        .unwrap_or(false);
        // Only this task can claim the matching response, and only after the load.
        if !pending.finish(&url) || !loaded {
            let _ = window.destroy();
            return Err("print unavailable".into());
        }

        let (ready, mut received) = tauri::async_runtime::channel(1);
        let preview = window.clone();
        let result = if window
            .with_webview(move |native| {
                let _ = ready.try_send(start_sheet(native, preview, url));
            })
            .is_ok()
        {
            received.recv().await.unwrap_or(Err("print unavailable"))
        } else {
            Err("print unavailable")
        };
        if result.is_err() {
            let _ = window.destroy();
        }
        result.map_err(String::from)
    }

    #[cfg(test)]
    mod tests {
        use super::PendingPage;

        #[test]
        fn late_print_load_cannot_claim_a_new_draft() {
            let pages = PendingPage::default();
            let old = pages.reserve("first".into()).unwrap();
            assert!(pages.reserve("busy".into()).is_err());
            assert!(!pages.finish(&old));
            let new = pages.reserve("second".into()).unwrap();
            assert_ne!(old, new);
            assert!(pages.serve(&old).is_none());
            assert!(!pages.finish(&old));
            assert_eq!(pages.serve(&new).as_deref(), Some("second"));
            assert!(pages.serve(&new).is_none());
            assert!(pages.finish(&new));
            assert!(!pages.finish(&new));
        }
    }
}
