//! Exercise the built UI in its system WebView, with generated documents and
//! production IPC. The real choosers are used in the opt-in macOS tests.
use nine_hundred_word_lib::{desktop_builder, handle_run_event};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::{webview::PageLoadEvent, Listener, Manager, State};
use word_core::{
    Block, Document, Heading, Inline, InlineMark, NoteKind, PageField, ParagraphBreakSide,
    TrackedChange, TrackedChangeKind,
};

const EVERYDAY_DRAFT: &str = "everyday.odt";
const CONTENTS_REVIEW_DRAFT: &str = "contents-review.odt";
const TRACKED_TRANSFER_SOURCE: &str = "tracked-transfer-source.odt";
const TRACKED_TRANSFER_DRAFT: &str = "tracked-transfer.odt";

#[cfg(target_os = "macos")]
mod native_dialogs;
#[cfg(target_os = "macos")]
mod native_quit;
#[cfg(target_os = "macos")]
mod native_selection;

#[derive(Clone, Copy)]
enum Workflow {
    Standard {
        preview: bool,
    },
    MinimumLayout,
    #[cfg(target_os = "macos")]
    NativeQuit(native_quit::Decision),
    #[cfg(target_os = "macos")]
    NativeDialogs {
        select_file: bool,
    },
}

impl Workflow {
    fn uses_mock_pickers(self) -> bool {
        #[cfg(target_os = "macos")]
        {
            !matches!(self, Self::NativeDialogs { .. })
        }
        #[cfg(not(target_os = "macos"))]
        {
            true
        }
    }
}

struct Pickers {
    dir: PathBuf,
    saves: AtomicUsize,
    opens: AtomicUsize,
}

#[tauri::command]
fn save(pickers: State<'_, Pickers>) -> Option<PathBuf> {
    let path = match pickers.saves.fetch_add(1, Ordering::SeqCst) {
        0 => return None,
        1 => "missing/rejected.odt",
        2 => "draft.odt",
        3 => "output.pdf",
        4 => "review.pdf",
        5 => EVERYDAY_DRAFT,
        6 => CONTENTS_REVIEW_DRAFT,
        7 => TRACKED_TRANSFER_DRAFT,
        _ => return None,
    };
    Some(pickers.dir.join(path))
}

#[tauri::command]
fn open(pickers: State<'_, Pickers>) -> PathBuf {
    let file = match pickers.opens.fetch_add(1, Ordering::SeqCst) {
        1 => "read-only.odt",
        3 => "review.odt",
        4 if pickers.dir.join(EVERYDAY_DRAFT).is_file() => EVERYDAY_DRAFT,
        5 => CONTENTS_REVIEW_DRAFT,
        6 => TRACKED_TRANSFER_SOURCE,
        7 => TRACKED_TRANSFER_DRAFT,
        _ => "draft.odt",
    };
    pickers.dir.join(file)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if tauri::is_dev() {
        return Err("Build the UI and pass --features tauri/custom-protocol".into());
    }
    let mut args = std::env::args_os().skip(1);
    let option = args
        .next()
        .map(|arg| {
            arg.into_string()
                .map_err(|_| "invalid native workflow flag")
        })
        .transpose()?;
    let workflow = match option.as_deref() {
        None => Workflow::Standard { preview: false },
        Some("--minimum-layout-test") => Workflow::MinimumLayout,
        #[cfg(target_os = "macos")]
        Some("--preview") => Workflow::Standard { preview: true },
        #[cfg(target_os = "macos")]
        Some("--dialogs-test") => Workflow::NativeDialogs { select_file: false },
        #[cfg(target_os = "macos")]
        Some("--selection-test") => {
            if std::env::var_os("CI").is_some() {
                return Err("the native selection test requires a supervised macOS session".into());
            }
            Workflow::NativeDialogs { select_file: true }
        }
        #[cfg(target_os = "macos")]
        Some("--quit-test") => return native_quit::run_cases(),
        #[cfg(target_os = "macos")]
        Some("--quit-test-child") => {
            let decision = args.next().ok_or("missing quit decision")?;
            let decision = native_quit::Decision::parse(&decision)?;
            let dir = PathBuf::from(args.next().ok_or("missing test directory")?);
            if dir.read_dir()?.next().is_some() {
                return Err("native Quit test directory must be empty".into());
            }
            return run_workflow(&dir, Workflow::NativeQuit(decision));
        }
        #[cfg(not(target_os = "macos"))]
        Some(
            "--preview" | "--dialogs-test" | "--selection-test" | "--quit-test"
            | "--quit-test-child",
        ) => {
            return Err("this native workflow option requires macOS".into());
        }
        Some(flag) => return Err(format!("unknown native workflow option {flag}").into()),
    };
    let dir = tempfile::tempdir()?;
    run_workflow(dir.path(), workflow)
}

fn run_workflow(dir: &Path, workflow: Workflow) -> Result<(), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let measure_idle = std::env::var("WORD_MEASURE_IDLE").as_deref() == Ok("1");
    // Use isolated storage, including the recovery folder, before starting Tauri.
    for key in ["TMPDIR", "TMP", "TEMP"] {
        std::env::set_var(key, dir);
    }
    let mut context = tauri::generate_context!();
    context.config_mut().identifier =
        format!("com.900labs.smoke.{}", uuid::Uuid::new_v4().simple());
    let minimum_size = if matches!(workflow, Workflow::MinimumLayout) {
        let window = context
            .config_mut()
            .app
            .windows
            .iter_mut()
            .find(|window| window.label == "main")
            .ok_or("missing main window")?;
        window.width = window.min_width.ok_or("missing minimum window width")?;
        window.height = window.min_height.ok_or("missing minimum window height")?;
        Some((window.width, window.height))
    } else {
        None
    };
    #[cfg(target_os = "macos")]
    let selection_path = matches!(workflow, Workflow::NativeDialogs { select_file: true })
        .then(|| native_selection::target(dir))
        .transpose()?;
    #[cfg(target_os = "macos")]
    let observer_path = selection_path.clone();
    #[cfg(target_os = "macos")]
    let timeout = if selection_path.is_some() {
        if let Some(window) = context
            .config_mut()
            .app
            .windows
            .iter_mut()
            .find(|window| window.label == "main")
        {
            window.title = "900Word generated chooser test".into();
        }
        Duration::from_secs(260)
    } else {
        Duration::from_secs(60)
    };
    #[cfg(not(target_os = "macos"))]
    let timeout = Duration::from_secs(60);
    let (result, receive) = mpsc::channel::<String>();
    let mut app = desktop_builder();
    if workflow.uses_mock_pickers() {
        write_fixtures(dir)?;
        app = app
            .manage(Pickers {
                dir: dir.to_owned(),
                saves: AtomicUsize::new(0),
                opens: AtomicUsize::new(0),
            })
            .plugin(
                tauri::plugin::Builder::<tauri::Wry>::new("dialog")
                    .invoke_handler(tauri::generate_handler![open, save])
                    .build(),
            );
    }
    let app = app
        .setup(move |app| {
            if let Some((width, height)) = minimum_size {
                let window = app
                    .get_webview_window("main")
                    .ok_or("missing main window")?;
                let scale = window.scale_factor()?;
                let inner = window.inner_size()?.to_logical::<f64>(scale);
                let outer = window.outer_size()?.to_logical::<f64>(scale);
                println!(
                    "Minimum window requested at {width}×{height}, native inner {}×{}, outer {}×{}",
                    inner.width, inner.height, outer.width, outer.height
                );
                if ![inner, outer].iter().any(|size| {
                    (size.width - width).abs() <= 1.0 && (size.height - height).abs() <= 1.0
                }) {
                    return Err("desktop window is not at its configured minimum size".into());
                }
            }
            if measure_idle {
                app.listen("probe-idle-start", move |_| {
                    println!(
                        "Ready for idle sample at {} ms",
                        started.elapsed().as_millis()
                    );
                });
                app.listen("probe-idle-end", move |_| {
                    println!(
                        "Idle sample complete at {} ms",
                        started.elapsed().as_millis()
                    );
                });
            }
            let handle = app.handle().clone();
            app.listen("probe-close", move |_| {
                handle.get_webview_window("main").unwrap().close().unwrap();
            });
            let handle = app.handle().clone();
            app.listen("probe-quit", move |_| handle.exit(0));
            #[cfg(target_os = "macos")]
            if let Workflow::NativeQuit(decision) = workflow {
                native_quit::register_handlers(app, decision);
            }
            #[cfg(target_os = "macos")]
            if let Workflow::NativeDialogs { .. } = workflow {
                if let Some(path) = observer_path {
                    native_selection::observe(app.handle().clone(), path);
                } else {
                    let handle = app.handle().clone();
                    app.once("probe-dialogs-ready", move |_| {
                        native_dialogs::observe(handle)
                    });
                }
            }
            let handle = app.handle().clone();
            app.listen("probe-result", move |event| {
                let _ = result.send(event.payload().to_owned());
                handle.exit(123);
            });
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(timeout);
                handle.exit(124);
            });
            Ok(())
        })
        .on_page_load(move |view, event| {
            if view.label() == "main" && event.event() == PageLoadEvent::Finished {
                println!("Desktop page load in {} ms", started.elapsed().as_millis());
                if measure_idle {
                    view.eval("window.measureIdle = true;")
                        .expect("enable idle measurement");
                }
                if minimum_size.is_some() {
                    view.eval("window.probeMinimumLayout = true;")
                        .expect("enable minimum layout check");
                }
                match workflow {
                    Workflow::Standard { preview: true } => view
                        .eval("window.probePrintPreview = true;")
                        .expect("enable preview check"),
                    #[cfg(target_os = "macos")]
                    Workflow::NativeQuit(decision) => view
                        .eval(format!("window.probeNativeQuit = '{}';", decision.name()))
                        .expect("enable AppKit Quit check"),
                    #[cfg(target_os = "macos")]
                    Workflow::NativeDialogs { select_file: false } => view
                        .eval("window.probeNativeDialogs = true;")
                        .expect("enable native chooser check"),
                    #[cfg(target_os = "macos")]
                    Workflow::NativeDialogs { select_file: true } => view
                        .eval("window.probeNativeSelection = true;")
                        .expect("enable positive native chooser check"),
                    Workflow::Standard { preview: false } | Workflow::MinimumLayout => {}
                }
                view.eval(include_str!("probe.js"))
                    .expect("launch workflow");
            }
        })
        .build(context)?;
    let exit_code = app.run_return(|handle, event| {
        if !matches!(
            &event,
            tauri::RunEvent::ExitRequested {
                code: Some(123 | 124),
                ..
            }
        ) {
            handle_run_event(handle, event);
        }
    });
    let outcome = match receive.try_recv() {
        Ok(report) => report,
        #[cfg(target_os = "macos")]
        Err(_) if matches!(workflow, Workflow::NativeQuit(_)) && exit_code == 0 => {
            // The supervisor verifies the checkpoint and saved bytes after exit.
            return Ok(());
        }
        Err(_) => {
            return Err(format!("Native workflow timed out or exited early ({exit_code})").into());
        }
    };
    println!("Desktop workflow {outcome}");
    let result: serde_json::Value = serde_json::from_str(&outcome)?;
    if result["ok"] != true {
        return Err("Native workflow failed".into());
    }
    #[cfg(target_os = "macos")]
    if let Workflow::NativeDialogs { .. } = workflow {
        if let Some(path) = selection_path {
            verify_saved_draft(&fs::read(path)?)?;
            println!("Generated ODT decoded with the expected text and bold formatting");
        }
        return Ok(());
    }
    verify_saved_draft(&fs::read(dir.join("draft.odt"))?)?;
    assert!(fs::read(dir.join("output.pdf"))?.starts_with(b"%PDF-"));
    assert!(!dir.join("missing/rejected.odt").exists());
    let review_pdf = fs::read(dir.join("review.pdf"))?;
    assert!(String::from_utf8_lossy(&review_pdf).contains("Generated pending deletion"));
    if matches!(workflow, Workflow::MinimumLayout) {
        for view in ["start", "blankHome"] {
            assert!(result["minimumLayout"][view]["workspaceHeight"]
                .as_u64()
                .is_some_and(|height| height >= 200));
        }
    }
    if matches!(
        workflow,
        Workflow::Standard { preview: false } | Workflow::MinimumLayout
    ) {
        assert_eq!(result["everydayDraftRestored"], true);
        verify_everyday_draft(&fs::read(dir.join(EVERYDAY_DRAFT))?)?;
        println!("Generated everyday ODT decoded with the replaced text, page break, list, table and footnote");
        assert_eq!(result["contentsDraftRestored"], true);
        assert_eq!(result["trackedChangeReviewed"], true);
        assert_eq!(result["sessionHistoryRestored"], true);
        verify_contents_review_draft(&fs::read(dir.join(CONTENTS_REVIEW_DRAFT))?)?;
        println!("Generated contents and review ODT decoded with its custom entry, heading target and pending deletion");
        assert_eq!(result["pastePreviewApplied"], true);
        assert_eq!(result["trackedPasteReviewed"], true);
        assert_eq!(result["trackedDropRecorded"], true);
        verify_tracked_transfer_draft(&fs::read(dir.join(TRACKED_TRANSFER_DRAFT))?)?;
        println!("Generated paste ODT decoded with shared insertion IDs on the inserted text and paragraph boundaries");
    }
    Ok(())
}

fn write_fixtures(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut unsupported = Document::new_untitled();
    let Block::Paragraph(para) = &mut unsupported.sections[0].blocks[0] else {
        panic!("missing paragraph")
    };
    para.inlines.push(Inline::field(PageField::PageNumber));
    fs::write(
        dir.join("read-only.odt"),
        word_odf::write_odt_bytes(&unsupported)?,
    )?;
    let mut review = Document::new_untitled();
    let Block::Paragraph(para) = &mut review.sections[0].blocks[0] else {
        panic!("missing paragraph")
    };
    let mut deleted = Inline::text("Generated pending deletion");
    deleted.tracked_change = Some(TrackedChange::new(TrackedChangeKind::Deletion));
    para.inlines.push(deleted);
    fs::write(dir.join("review.odt"), word_odf::write_odt_bytes(&review)?)?;
    let mut transfer = Document::new_untitled();
    let blocks = &mut transfer.sections[0].blocks;
    let Block::Paragraph(para) = &mut blocks[0] else {
        panic!("missing paragraph")
    };
    para.inlines
        .push(Inline::text("Status: OLD. Keep the checklist."));
    blocks.insert(
        0,
        Block::Heading(Heading {
            bookmark_id: None,
            level: 1,
            inlines: vec![Inline::text("Transfer checklist")],
        }),
    );
    fs::write(
        dir.join(TRACKED_TRANSFER_SOURCE),
        word_odf::write_odt_bytes(&transfer)?,
    )?;
    Ok(())
}

fn verify_saved_draft(bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let doc = word_odf::read_odt_bytes(bytes)?;
    let Block::Paragraph(para) = &doc.sections[0].blocks[0] else {
        panic!("missing paragraph")
    };
    assert_eq!(doc.sections[0].blocks.len(), 1);
    assert_eq!(para.inlines.len(), 1);
    assert_eq!(para.inlines[0].text, "Sample 李明");
    assert!(para.inlines[0].marks.contains(&InlineMark::Bold));
    Ok(())
}

fn verify_everyday_draft(bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let doc = word_odf::read_odt_bytes(bytes)?;
    let [Block::Paragraph(paragraph), Block::PageBreak, Block::List(list), Block::Table(table)] =
        doc.sections[0].blocks.as_slice()
    else {
        return Err("expected a saved paragraph, page break, list and table".into());
    };
    assert_eq!(
        text_without_note_refs(&paragraph.inlines),
        "Checklist: ready ready"
    );
    let references: Vec<_> = paragraph
        .inlines
        .iter()
        .filter_map(|inline| inline.note_reference.as_ref())
        .collect();
    let [reference] = references.as_slice() else {
        return Err("expected one anchored footnote in the saved paragraph".into());
    };
    assert_eq!(reference.kind, NoteKind::Footnote);
    assert_eq!(reference.label, "1");
    assert_eq!(doc.notes.len(), 1);
    let note = &doc.notes[&reference.id];
    assert_eq!(note.kind, NoteKind::Footnote);
    assert_eq!(note.body, "Check the generated inventory before sending.");

    assert!(doc.lists[&list.definition_id].ordered);
    assert_eq!(list.items.len(), 2);
    for (item, text) in list
        .items
        .iter()
        .zip(["Pack the folder", "Confirm the count"])
    {
        assert_eq!(item.level, 1);
        assert_eq!(single_paragraph_text(&item.blocks), text);
    }

    assert_eq!(table.rows.len(), 2);
    for (row, values) in table.rows.iter().zip([["Item", "Count"], ["Folders", "2"]]) {
        assert_eq!(row.cells.len(), 2);
        for (cell, text) in row.cells.iter().zip(values) {
            assert_eq!(single_paragraph_text(&cell.blocks), text);
        }
    }
    Ok(())
}

fn single_paragraph_text(blocks: &[Block]) -> String {
    let [Block::Paragraph(paragraph)] = blocks else {
        panic!("expected a single generated paragraph")
    };
    text_without_note_refs(&paragraph.inlines)
}

fn verify_contents_review_draft(bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let doc = word_odf::read_odt_bytes(bytes)?;
    let blocks = &doc.sections[0].blocks;
    let contents = blocks
        .iter()
        .find_map(|block| match block {
            Block::TableOfContents(contents) => Some(contents),
            _ => None,
        })
        .ok_or("expected saved table of contents")?;
    let heading = blocks
        .iter()
        .find_map(|block| match block {
            Block::Heading(heading) => Some(heading),
            _ => None,
        })
        .ok_or("expected saved heading")?;
    assert_eq!(heading.level, 1);
    assert_eq!(text_without_note_refs(&heading.inlines), "Generated agenda");
    assert_eq!(contents.title, "Meeting guide");
    let [entry] = contents.entries.as_slice() else {
        return Err("expected one saved contents entry".into());
    };
    assert_eq!(entry.text, "Agenda overview");
    assert_eq!(entry.level, 1);
    assert_eq!(
        heading.bookmark_id.as_ref(),
        Some(&entry.target_bookmark_id)
    );

    let body = blocks
        .iter()
        .find_map(|block| match block {
            Block::Paragraph(paragraph) if !paragraph.inlines.is_empty() => Some(paragraph),
            _ => None,
        })
        .ok_or("expected saved review paragraph")?;
    assert_eq!(
        text_without_note_refs(&body.inlines),
        "Check the folder. Draft reminder."
    );
    let pending: Vec<_> = body
        .inlines
        .iter()
        .filter_map(|inline| {
            inline
                .tracked_change
                .as_ref()
                .map(|change| (change.kind, inline.text.as_str()))
        })
        .collect();
    assert_eq!(pending, [(TrackedChangeKind::Deletion, " Draft reminder.")]);
    Ok(())
}

fn text_without_note_refs(inlines: &[Inline]) -> String {
    inlines
        .iter()
        .filter(|inline| inline.note_reference.is_none())
        .map(|inline| inline.text.as_str())
        .collect()
}

fn verify_tracked_transfer_draft(bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let doc = word_odf::read_odt_bytes(bytes)?;
    let [Block::Heading(heading), Block::Paragraph(first), Block::Paragraph(middle), Block::Paragraph(last)] =
        doc.sections[0].blocks.as_slice()
    else {
        return Err("expected a saved heading and three body paragraphs".into());
    };
    assert_eq!(heading.level, 1);
    assert_eq!(
        text_without_note_refs(&heading.inlines),
        "Transfer checklist"
    );
    assert!(heading
        .inlines
        .iter()
        .all(|inline| inline.tracked_change.is_none()));
    assert_eq!(text_without_note_refs(&first.inlines), "Status: OLDBoxed");
    assert_eq!(text_without_note_refs(&middle.inlines), "Counted");
    assert_eq!(
        text_without_note_refs(&last.inlines),
        "Ready. Keep the checklist."
    );
    let deletion = first
        .inlines
        .iter()
        .find_map(|inline| {
            let change = inline.tracked_change.as_ref()?;
            (change.kind == TrackedChangeKind::Deletion && inline.text == "OLD").then_some(change)
        })
        .ok_or("expected the selected text to remain as a pending deletion")?;

    let [first_insertion, middle_insertion, last_insertion] =
        [first, middle, last].map(|paragraph| {
            paragraph.inlines.iter().find_map(|inline| {
                let change = inline.tracked_change.as_ref()?;
                (change.kind == TrackedChangeKind::Insertion && !inline.text.is_empty())
                    .then_some((&inline.text, change))
            })
        });
    let (
        Some((first_text, change)),
        Some((middle_text, middle_change)),
        Some((last_text, last_change)),
    ) = (first_insertion, middle_insertion, last_insertion)
    else {
        return Err("expected one inserted run in each saved paragraph".into());
    };
    assert_eq!(
        [
            first_text.as_str(),
            middle_text.as_str(),
            last_text.as_str()
        ],
        ["Boxed", "Counted", "Ready"]
    );
    assert_ne!(change.id, deletion.id);
    assert_eq!(change, middle_change);
    assert_eq!(change, last_change);
    let mut previous_ordinal = None;
    for (left, right) in [(first, middle), (middle, last)] {
        let after = left.inlines.last().and_then(Inline::paragraph_break_change);
        let before = right
            .inlines
            .first()
            .and_then(Inline::paragraph_break_change);
        let (Some(after), Some(before)) = (after, before) else {
            return Err("expected both markers of a saved paragraph boundary".into());
        };
        let TrackedChangeKind::ParagraphBreak {
            ordinal,
            side: ParagraphBreakSide::After,
        } = after.kind
        else {
            return Err("expected a saved paragraph-end marker".into());
        };
        assert_eq!(after.id, change.id);
        assert_eq!(before.id, change.id);
        assert_eq!(
            before.kind,
            TrackedChangeKind::ParagraphBreak {
                ordinal,
                side: ParagraphBreakSide::Before
            }
        );
        assert_ne!(previous_ordinal, Some(ordinal));
        previous_ordinal = Some(ordinal);
    }
    Ok(())
}
