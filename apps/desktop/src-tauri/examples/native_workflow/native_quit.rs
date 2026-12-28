use super::{verify_saved_draft, Pickers};
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
use std::ffi::OsStr;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{Listener, Manager};

const CHECKPOINT: &str = "native-quit-checkpoint.json";
const SAVED_BEFORE_DISCARD: &str = "before-discard.odt";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Decision {
    Save,
    Discard,
}

impl Decision {
    pub(super) fn parse(value: &OsStr) -> Result<Self, &'static str> {
        match value.to_str() {
            Some("save") => Ok(Self::Save),
            Some("discard") => Ok(Self::Discard),
            _ => Err("unrecognized native Quit decision"),
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Save => "save",
            Self::Discard => "discard",
        }
    }
}

pub(super) fn register_handlers(app: &tauri::App, decision: Decision) {
    let requests = Arc::new(AtomicUsize::new(0));
    let handle = app.handle().clone();
    let native_requests = Arc::clone(&requests);
    app.listen("probe-appkit-quit", move |_| {
        let native_requests = Arc::clone(&native_requests);
        if let Err(error) = handle.run_on_main_thread(move || {
            native_requests.fetch_add(1, Ordering::SeqCst);
            let marker = MainThreadMarker::new().expect("terminate requires the main thread");
            // Use this process's AppKit entry point for ordinary termination.
            NSApplication::sharedApplication(marker).terminate(None);
        }) {
            eprintln!("could not request AppKit Quit: {error}");
            handle.exit(123);
        }
    });

    let handle = app.handle().clone();
    app.listen("probe-native-quit-checkpoint", move |event| {
        let pickers = handle.state::<Pickers>();
        if let Err(error) = record_checkpoint(
            &pickers.dir,
            decision,
            event.payload(),
            requests.load(Ordering::SeqCst),
            pickers.saves.load(Ordering::SeqCst),
        ) {
            eprintln!("could not record AppKit Quit checkpoint: {error}");
            handle.exit(123);
        }
    });
}

fn record_checkpoint(
    dir: &Path,
    decision: Decision,
    payload: &str,
    requests: usize,
    save_picks: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut report: serde_json::Value = serde_json::from_str(payload)?;
    let has_saved_file = decision == Decision::Discard;
    let expected_text = if has_saved_file {
        "Sample 李明 discarded"
    } else {
        "Sample 李明"
    };
    if report["decision"] != decision.name()
        || report["beforeQuitText"] != expected_text
        || report["dirty"] != true
        || report["hasPath"] != has_saved_file
        || requests != 4
        || save_picks != 2 + usize::from(has_saved_file)
    {
        return Err(format!(
            "unexpected checkpoint {report}, {requests} requests, {save_picks} picker calls"
        )
        .into());
    }

    let draft = dir.join("draft.odt");
    if has_saved_file {
        fs::copy(draft, dir.join(SAVED_BEFORE_DISCARD))?;
    } else if draft.try_exists()? {
        return Err("draft was written before Save and Quit".into());
    }
    report["appKitRequests"] = requests.into();
    report["savePickerCallsBeforeQuit"] = save_picks.into();
    fs::write(dir.join(CHECKPOINT), serde_json::to_vec(&report)?)?;
    Ok(())
}

pub(super) fn run_cases() -> Result<(), Box<dyn std::error::Error>> {
    let executable = std::env::current_exe()?;
    for decision in [Decision::Save, Decision::Discard] {
        let dir = tempfile::tempdir()?;
        // AppKit itself may terminate the process and skip the child's Rust tail.
        let mut child = Command::new(&executable)
            .args(["--quit-test-child", decision.name()])
            .arg(dir.path())
            .spawn()?;
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if started.elapsed() > Duration::from_secs(70) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("AppKit Quit {} case timed out", decision.name()).into());
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        if !status.success() {
            return Err(format!("AppKit Quit {} case failed: {status}", decision.name()).into());
        }
        let report = fs::read_to_string(dir.path().join(CHECKPOINT)).map_err(|error| {
            format!(
                "AppKit Quit {} exited without the draft checkpoint: {error}",
                decision.name()
            )
        })?;
        let saved = fs::read(dir.path().join("draft.odt"))?;
        verify_saved_draft(&saved)?;
        if decision == Decision::Discard
            && saved != fs::read(dir.path().join(SAVED_BEFORE_DISCARD))?
        {
            return Err("Discard and Quit changed the saved document bytes".into());
        }
        if dir.path().join("missing/rejected.odt").try_exists()? {
            return Err("failed Quit save left an output file".into());
        }
        println!(
            "AppKit Quit {} passed with {status} {report}",
            decision.name()
        );
    }
    Ok(())
}
