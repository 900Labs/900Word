use crate::{DocumentExitAction, DOCUMENT_EXIT_EVENT, MAIN_WINDOW};
use objc2::{
    encode::Encode,
    ffi,
    runtime::{AnyClass, AnyObject, Imp, NSObjectProtocol, Sel},
    sel, MainThreadMarker,
};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use std::{cell::RefCell, ffi::CString, io, mem, panic::catch_unwind};
use tauri::{plugin::TauriPlugin, AppHandle, Emitter, Manager, RunEvent, Wry};

thread_local! {
    static QUIT_APP: RefCell<Option<AppHandle>> = const { RefCell::new(None) };
}

pub(super) fn plugin() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("macos-termination")
        .setup(|app, _| {
            install(app)?;
            Ok(())
        })
        .on_event(|_, event| {
            if matches!(event, RunEvent::Exit) {
                QUIT_APP.with(|slot| slot.borrow_mut().take());
            }
        })
        .build()
}

fn install(app: &AppHandle) -> io::Result<()> {
    let main_thread = MainThreadMarker::new()
        .ok_or_else(|| io::Error::other("macOS termination guard must start on the main thread"))?;
    let application = NSApplication::sharedApplication(main_thread);
    let delegate = application
        .delegate()
        .ok_or_else(|| io::Error::other("macOS application delegate unavailable"))?;
    let delegate_object: &AnyObject = (*delegate).as_ref();
    let class = delegate_object.class();
    let selector = sel!(applicationShouldTerminate:);

    // Tao 0.35.3 installs this dedicated delegate. Review the hook on runtime
    // upgrades before allowing a different class or handler to own termination.
    if class.name() != c"TaoAppDelegateParent" {
        return Err(io::Error::other(
            "macOS termination guard did not find the Tao delegate",
        ));
    }
    if class.instance_method(selector).is_some() || delegate.respondsToSelector(selector) {
        return Err(io::Error::other(
            "macOS application delegate already handles termination",
        ));
    }

    add_termination_method(class, selector)?;
    QUIT_APP.with(|slot| slot.replace(Some(app.clone())));
    Ok(())
}

fn add_termination_method(class: &AnyClass, selector: Sel) -> io::Result<()> {
    // On macOS 15 the optional NSApplicationDelegate protocol metadata can be
    // absent at runtime. Encode the declared AppKit signature just as objc2's
    // ClassBuilder does, including the implicit receiver and selector.
    let types = CString::new(format!(
        "{}{}{}{}",
        NSApplicationTerminateReply::ENCODING,
        <&AnyObject>::ENCODING,
        Sel::ENCODING,
        <&NSApplication>::ENCODING,
    ))
    .map_err(io::Error::other)?;

    type TerminationMethod =
        extern "C-unwind" fn(&AnyObject, Sel, &NSApplication) -> NSApplicationTerminateReply;
    let callback: TerminationMethod = application_should_terminate;
    // SAFETY: Objective-C stores the typed callback as an opaque IMP and invokes it
    // using the AppKit protocol signature. class_addMethod adds an absent selector
    // to the current delegate's concrete class without replacing a method or delegate.
    let installed = unsafe {
        let implementation = mem::transmute::<TerminationMethod, Imp>(callback);
        ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            selector,
            implementation,
            types.as_ptr(),
        )
    };
    if !installed.as_bool() {
        return Err(io::Error::other(
            "could not register macOS termination guard",
        ));
    }
    class
        .verify_sel::<(&NSApplication,), NSApplicationTerminateReply>(selector)
        .map_err(|error| io::Error::other(format!("invalid termination signature: {error}")))
}

extern "C-unwind" fn application_should_terminate(
    _delegate: &AnyObject,
    _selector: Sel,
    _application: &NSApplication,
) -> NSApplicationTerminateReply {
    use NSApplicationTerminateReply as Reply;

    if MainThreadMarker::new().is_none() {
        return Reply::TerminateCancel;
    }

    // Keep Rust panics from crossing AppKit. Refuse termination if dispatch fails.
    catch_unwind(|| {
        let Some(app) = QUIT_APP.with(|slot| slot.borrow().clone()) else {
            return Reply::TerminateNow;
        };
        let Some(window) = app.get_webview_window(MAIN_WINDOW) else {
            return Reply::TerminateNow;
        };

        // Return to the ordinary run loop so the editor can flush its pending edits
        // and open the same dialog as Cmd-Q. Approval uses the existing Tauri exit.
        // Dock Quit is also available on a minimized or hidden document.
        // Make its decision visible without changing the document or selection.
        let _ = app.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = window.emit_to(MAIN_WINDOW, DOCUMENT_EXIT_EVENT, DocumentExitAction::Quit);
        Reply::TerminateCancel
    })
    .unwrap_or(Reply::TerminateCancel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::{class, runtime::ClassBuilder};

    #[test]
    fn registers_typed_quit_method_without_protocol_metadata_and_refuses_replacement() {
        let class = ClassBuilder::new(c"Word900TestQuitDelegate", class!(NSObject))
            .unwrap()
            .register();
        let selector = sel!(applicationShouldTerminate:);
        add_termination_method(class, selector).unwrap();
        class
            .verify_sel::<(&NSApplication,), NSApplicationTerminateReply>(selector)
            .unwrap();
        assert!(add_termination_method(class, selector).is_err());
    }
}
