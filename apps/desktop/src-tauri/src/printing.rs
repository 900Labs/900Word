//! Keep generated HTML out of the editor document. On macOS Tauri redirects
//! window.print() to the whole WebView, so the printable page needs its own view.
use super::{prepare_print_html, AppState};
#[cfg(target_os = "macos")]
pub(super) use preview::close;
use tauri::{Builder, State, WebviewWindow, Wry};

pub(super) fn configure(builder: Builder<Wry>) -> Builder<Wry> {
    #[cfg(target_os = "macos")]
    let builder = preview::configure(builder);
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
    use std::sync::{mpsc, Mutex};
    use std::time::Duration;
    use tauri::{
        http::Response,
        webview::{NewWindowResponse, PageLoadEvent},
        AppHandle, Builder, Manager, WebviewUrl, WebviewWindowBuilder, Wry,
    };

    const LABEL: &str = "print-preview";
    const URL: &str = "wordprint://localhost/page";
    // A one-use response in memory. No temporary file or network listener.
    #[derive(Default)]
    struct PendingPage(Mutex<Option<String>>);

    pub(super) fn configure(builder: Builder<Wry>) -> Builder<Wry> {
        builder.manage(PendingPage::default()).register_uri_scheme_protocol(
            "wordprint",
            |ctx, request| {
                let page = if ctx.webview_label() == LABEL && request.uri() == URL {
                    ctx.app_handle().state::<PendingPage>().0.lock().ok().and_then(|mut slot| slot.take())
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

    pub(super) async fn open(app: &AppHandle, html: String) -> Result<(), String> {
        if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.set_focus();
            return Err("print preview already open".into());
        }
        let pending = app.state::<PendingPage>();
        {
            let mut slot = pending.0.lock().map_err(|_| "print unavailable")?;
            if slot.is_some() {
                return Err("print preview already open".into());
            }
            *slot = Some(html);
        }

        let (sender, receiver) = mpsc::sync_channel(1);
        let first_navigation = std::sync::atomic::AtomicBool::new(true);
        let window = WebviewWindowBuilder::new(
            app,
            LABEL,
            WebviewUrl::CustomProtocol(URL.parse().expect("static print URL")),
        )
        .title("900Word")
        .incognito(true)
        .on_navigation(move |url| {
            url.as_str() == URL && first_navigation.swap(false, std::sync::atomic::Ordering::AcqRel)
        })
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_page_load(move |view, event| {
            if event.event() == PageLoadEvent::Finished && event.url().as_str() == URL {
                // Never print an error page or initiate another print on reload.
                if view
                    .state::<PendingPage>()
                    .0
                    .lock()
                    .is_ok_and(|slot| slot.is_none())
                {
                    let _ = sender.try_send(view.print().map_err(|_| "print unavailable"));
                }
            }
        })
        .build();
        let result = if window.is_ok() {
            tauri::async_runtime::spawn_blocking(move || {
                receiver.recv_timeout(Duration::from_secs(15))
            })
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or(Err("print unavailable"))
        } else {
            Err("print unavailable")
        };
        if let Ok(mut slot) = pending.0.lock() {
            *slot = None;
        }
        if result.is_err() {
            if let Ok(window) = window {
                let _ = window.destroy();
            }
        }
        result.map_err(String::from)
    }
}
