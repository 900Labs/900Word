use block2::RcBlock;
use objc2::{rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSButton, NSView};
use objc2_foundation::{NSError, NSString};
use objc2_web_kit::WKWebView;
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

// Only click the enabled Cancel button in the sheet attached to this example's
// private preview. Never simulate a system-wide key or interact with a printer.
fn cancel_button(view: &NSView) -> Option<Retained<NSButton>> {
    if view.isHiddenOrHasHiddenAncestor() {
        return None;
    }
    let children = view.subviews();
    for index in 0..children.count() {
        let child = children.objectAtIndex(index);
        if let Some(button) = child.downcast_ref::<NSButton>() {
            if button.isEnabled()
                && !child.isHiddenOrHasHiddenAncestor()
                && (button.keyEquivalent().to_string() == "\u{1b}"
                    || button.title().to_string() == "Cancel")
            {
                return child.downcast::<NSButton>().ok();
            }
        }
        if let Some(button) = cancel_button(&child) {
            return Some(button);
        }
    }
    None
}

pub(super) fn cancel_preview(app: &AppHandle, round: u8) -> Result<(), &'static str> {
    let deadline = Instant::now() + Duration::from_secs(18);
    let get_preview = || app.get_webview_window("print-preview");
    let expected = if round == 1 {
        "Generated sheet one"
    } else {
        "Generated sheet two"
    };
    loop {
        if Instant::now() > deadline {
            return Err("no visible print sheet with a Cancel button");
        }
        thread::sleep(Duration::from_millis(100));
        let Some(preview) = get_preview() else {
            continue;
        };
        let (sender, receiver) = mpsc::channel();
        preview
            .with_webview(move |native| {
                // SAFETY: with_webview supplies a live WKWebView on the main thread.
                let Some(web) = (unsafe { native.inner().cast::<WKWebView>().as_ref() }) else {
                    return;
                };
                let Some(sheet) = web.window().and_then(|window| window.attachedSheet()) else {
                    return;
                };
                if !sheet.isVisible() {
                    return;
                }
                let Some(button) = sheet.contentView().and_then(|root| cancel_button(&root)) else {
                    return;
                };
                // Evaluate only in this test, without changing production page CSP.
                let script = NSString::from_str("document.body.innerText.trim()");
                let callback = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
                    // SAFETY: WebKit supplies a nullable borrowed result for this callback.
                    let text = unsafe { value.as_ref() }.and_then(|v| v.downcast_ref::<NSString>());
                    let matches =
                        error.is_null() && text.is_some_and(|s| s.to_string() == expected);
                    if button.window().as_deref() != Some(&*sheet) || !sheet.isVisible() {
                        let _ = sender.send(Err("sheet changed before cancellation"));
                        return;
                    }
                    // SAFETY: The enabled Cancel button belongs to our own visible sheet.
                    unsafe { button.performClick(None) };
                    let _ = sender.send(if matches {
                        Ok(())
                    } else {
                        Err("preview text mismatch")
                    });
                });
                // SAFETY: The callback matches WKWebView's copied completion block.
                unsafe { web.evaluateJavaScript_completionHandler(&script, Some(&callback)) };
            })
            .map_err(|_| "could not inspect preview")?;
        match receiver.recv_timeout(Duration::from_secs(4)) {
            Ok(result) => {
                result?;
                break;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => continue,
            Err(mpsc::RecvTimeoutError::Timeout) => return Err("unresponsive preview"),
        }
    }
    while get_preview().is_some() {
        if Instant::now() > deadline {
            return Err("preview remained after Cancel");
        }
        thread::sleep(Duration::from_millis(50));
    }
    println!("Sheet {round}: visible, generated text matched, Cancel dismissed preview");
    Ok(())
}
