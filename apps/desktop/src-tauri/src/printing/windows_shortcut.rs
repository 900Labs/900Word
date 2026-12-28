use tauri::{plugin::TauriPlugin, Webview, Wry};
use webview2_com::{
    AcceleratorKeyPressedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2AcceleratorKeyPressedEventArgs, ICoreWebView2AcceleratorKeyPressedEventArgs2,
        COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
        COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_PHYSICAL_KEY_STATUS,
    },
};
use windows::{
    core::{Interface, Result},
    Win32::UI::Input::KeyboardAndMouse::{
        GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_P, VK_RWIN, VK_SHIFT,
    },
};

const PRINT_KEYDOWN: &str = "window.dispatchEvent(new KeyboardEvent('keydown', { key: 'p', code: 'KeyP', ctrlKey: true, cancelable: true }));";

pub(super) fn plugin() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("windows-print-shortcut")
        .on_webview_ready(|webview| {
            if webview.label() != super::super::MAIN_WINDOW {
                return;
            }
            let editor = webview.clone();
            if let Err(error) = webview.with_webview(move |platform| {
                let handler = AcceleratorKeyPressedEventHandler::create(Box::new(
                    move |_, args| match args {
                        Some(args) => route_print_shortcut(&args, &editor),
                        None => Ok(()),
                    },
                ));
                // SAFETY: Tauri calls this closure on the controller's STA thread. WebView2
                // owns the registered handler until Wry closes the controller.
                let mut token = 0;
                let result = unsafe {
                    platform
                        .controller()
                        .add_AcceleratorKeyPressed(&handler, &mut token)
                };
                if let Err(error) = result {
                    eprintln!("Could not register the Windows print shortcut: {error}");
                }
            }) {
                eprintln!("Could not reach the Windows print shortcut controller: {error}");
            }
        })
        .build()
}

fn route_print_shortcut(
    args: &ICoreWebView2AcceleratorKeyPressedEventArgs,
    editor: &Webview<Wry>,
) -> Result<()> {
    // SAFETY: the controller invokes this handler on its window thread with live event
    // arguments. GetKeyState reads the modifier state for that thread's input queue.
    let repeated = unsafe {
        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
        let mut key = 0;
        args.KeyEventKind(&mut kind)?;
        args.VirtualKey(&mut key)?;
        if !is_print_shortcut(kind, key, |modifier| GetKeyState(i32::from(modifier.0)) < 0) {
            return Ok(());
        }

        // The browser checks its accelerator before delivering the DOM keydown.
        // Opt out of browser handling for this key while preserving normal DOM delivery.
        if args
            .cast::<ICoreWebView2AcceleratorKeyPressedEventArgs2>()
            .and_then(|event| event.SetIsBrowserAcceleratorKeyEnabled(false))
            .is_ok()
        {
            return Ok(());
        }

        // Older runtimes can only consume the whole event. Forward the same shortcut
        // to the editor after leaving the synchronous WebView2 callback.
        let mut state = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
        let repeated = args.PhysicalKeyStatus(&mut state).is_ok() && state.WasKeyDown.as_bool();
        args.SetHandled(true)?;
        repeated
    };
    if !repeated {
        let editor = editor.clone();
        tauri::async_runtime::spawn(async move {
            if let Err(error) = editor.eval(PRINT_KEYDOWN) {
                eprintln!("Could not forward the Windows print shortcut: {error}");
            }
        });
    }
    Ok(())
}

fn is_print_shortcut(
    kind: COREWEBVIEW2_KEY_EVENT_KIND,
    key: u32,
    pressed: impl Fn(VIRTUAL_KEY) -> bool,
) -> bool {
    matches!(
        kind,
        COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN | COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN
    ) && key == u32::from(VK_P.0)
        && pressed(VK_CONTROL)
        && ![VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
            .into_iter()
            .any(pressed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_F, VK_OEM_PLUS, VK_R};

    #[test]
    fn intercepts_only_bare_ctrl_p_keydown() {
        let keydown = COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN;
        let p = u32::from(VK_P.0);
        let control_only = |key| key == VK_CONTROL;
        assert!(is_print_shortcut(keydown, p, control_only));
        assert!(is_print_shortcut(
            COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
            p,
            control_only
        ));
        assert!(!is_print_shortcut(keydown, p, |_| false));
        assert!(!is_print_shortcut(
            COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP,
            p,
            control_only
        ));
        for extra in [VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN] {
            assert!(!is_print_shortcut(keydown, p, |key| key == VK_CONTROL || key == extra));
        }
        for key in [VK_F, VK_R, VK_OEM_PLUS] {
            assert!(!is_print_shortcut(keydown, u32::from(key.0), control_only));
        }
    }
}
