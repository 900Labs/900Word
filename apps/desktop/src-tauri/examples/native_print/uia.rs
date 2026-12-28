//! Observe only this example's WebView2 process and host. No global input or
//! printer API. Interaction is limited to the named, visible Cancel button.
use std::{
    error::Error,
    io::{self, IsTerminal},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};
use tauri::Manager;
use windows::Win32::{
    System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    },
    UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationInvokePattern,
        TreeScope_Children, TreeScope_Descendants, UIA_ButtonControlTypeId,
        UIA_ControlTypePropertyId, UIA_InvokePatternId, UIA_ProcessIdPropertyId,
    },
};

pub(super) fn browser_id(app: &tauri::App) -> Result<Receiver<u32>, Box<dyn Error>> {
    let (send, receive) = mpsc::channel();
    app.get_webview_window("main")
        .ok_or("missing editor")?
        .with_webview(move |webview| {
            let mut pid = 0;
            // SAFETY: Tauri supplies a live controller on its owning thread.
            let result = unsafe {
                webview
                    .controller()
                    .CoreWebView2()
                    .and_then(|view| view.BrowserProcessId(&mut pid))
            };
            if result.is_ok() && pid != 0 {
                let _ = send.send(pid);
            }
        })?;
    Ok(receive)
}

pub(super) fn check_sheet(browser: u32, round: u8, automated: bool) -> Result<(), Box<dyn Error>> {
    if !automated {
        if !io::stdin().is_terminal() {
            return Err("manual check needs a terminal".into());
        }
        if round == 2 {
            println!("Focus the editor and press Ctrl+P.");
        }
        println!("Inspect preview {round}. Check for a single generated line without editor controls. Click Cancel, then type the full line here:");
        let mut reply = String::new();
        io::stdin().read_line(&mut reply)?;
        let expected = if round == 1 {
            "Generated sheet one"
        } else {
            "Generated sheet two"
        };
        if reply.trim() != expected {
            return Err("preview text did not match".into());
        }
        return Ok(());
    }

    // SAFETY: the example uses a dedicated worker thread. Release all UIA
    // interfaces on that thread before balancing the successful COM init.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let result = cancel_preview(browser, round);
    unsafe { CoUninitialize() };
    result
}

fn find_cancel(
    ui: &IUIAutomation,
    browser: u32,
) -> Result<Option<IUIAutomationElement>, Box<dyn Error>> {
    let mut found = None;
    // SAFETY: all interfaces are local to the COM worker. Filter the desktop's
    // immediate children by PID before inspecting any descendants.
    unsafe {
        let desktop = ui.GetRootElement()?;
        let buttons = ui.CreatePropertyCondition(
            UIA_ControlTypePropertyId,
            &UIA_ButtonControlTypeId.0.into(),
        )?;
        for pid in [std::process::id(), browser] {
            let owner =
                ui.CreatePropertyCondition(UIA_ProcessIdPropertyId, &(pid as i32).into())?;
            let windows = desktop.FindAll(TreeScope_Children, &owner)?;
            for index in 0..windows.Length()? {
                let window = windows.GetElement(index)?;
                if window.CurrentIsOffscreen()?.as_bool() {
                    continue;
                }
                let name = window.CurrentName()?.to_string();
                let mut print =
                    matches!(name.as_str(), "Print" | "Print preview" | "Print Preview");
                let mut cancel = None;
                let controls = window.FindAll(TreeScope_Descendants, &buttons)?;
                for n in 0..controls.Length()? {
                    let control = controls.GetElement(n)?;
                    if control.CurrentIsOffscreen()?.as_bool() {
                        continue;
                    }
                    match control.CurrentName()?.to_string().as_str() {
                        "Print" | "&Print" => print = true,
                        "Cancel" if control.CurrentIsEnabled()?.as_bool() => {
                            if cancel.replace(control).is_some() {
                                return Err("ambiguous Cancel buttons".into());
                            }
                        }
                        _ => {}
                    }
                }
                if print && cancel.is_some() {
                    if found.is_some() {
                        return Err("multiple print dialogs".into());
                    }
                    found = cancel;
                }
            }
        }
    }
    Ok(found)
}

fn cancel_preview(browser: u32, round: u8) -> Result<(), Box<dyn Error>> {
    // SAFETY: MTA initialization succeeded on this worker.
    let ui: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)? };
    let deadline = Instant::now() + Duration::from_secs(22);
    let mut clicked = false;
    let mut absent = 0;
    while Instant::now() < deadline {
        thread::sleep(Duration::from_millis(150));
        match find_cancel(&ui, browser) {
            Ok(Some(button)) if !clicked => {
                // SAFETY: the only control invoked is the matching Cancel button.
                unsafe {
                    let cancel: IUIAutomationInvokePattern =
                        button.GetCurrentPatternAs(UIA_InvokePatternId)?;
                    println!("WebView2 sheet {round}: visible Print dialog, invoking Cancel");
                    cancel.Invoke()?;
                }
                clicked = true;
            }
            Ok(None) if clicked => {
                absent += 1;
                if absent == 2 {
                    println!("WebView2 sheet {round}: preview dismissed");
                    return Ok(());
                }
            }
            // A UI element may be destroyed between enumeration and inspection.
            // A failed observation is never evidence that dismissal succeeded.
            Err(error) if error.is::<windows::core::Error>() => absent = 0,
            Err(error) => return Err(error),
            _ => absent = 0,
        }
    }
    Err(if clicked {
        "print dialog remained visible"
    } else {
        "no accessible Print dialog with Cancel"
    }
    .into())
}
