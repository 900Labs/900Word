# Sprint 082 — Windows runtime, file selection and keyboard access

## Scope

Qualify F-014 on a hosted Windows desktop, check real file handling and keyboard access where available, and keep repeatable checks in the repository. All checks use generated documents. The sprint excludes signing, release publication and claims about older physical machines.

## Windows

[The first Windows runs](https://github.com/900Labs/900Word/actions/runs/52277122858) showed why cross-compilation alone was insufficient. Rust tests passed but both example programs exited with `STATUS_ENTRYPOINT_NOT_FOUND` before reaching the editor. The binaries imported `TaskDialogIndirect` and lacked the Common Controls v6 manifest that Tauri linked into the main application. The [build script](../../apps/desktop/src-tauri/build.rs) now links that same resource into the desktop examples. Independent inspection of both x64 GNU executables confirmed manifest ID 1, Common Controls 6 and the app icon.

The [Windows shortcut handler](../../apps/desktop/src-tauri/src/printing/windows_shortcut.rs) lets the document handle Ctrl+P without WebView2 taking over the shortcut. It leaves other combinations alone. On older runtimes without per-key browser control, it consumes that chord and forwards a local key event to the existing editor handler. See [Microsoft's accelerator API](https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2acceleratorkeypressedeventargs2).

The [print probe](../../apps/desktop/src-tauri/examples/native_print/probe.js) verifies the exact generated line on two separate print documents. The Windows path requires a `beforeprint` and `afterprint` for each. [UI Automation](../../apps/desktop/src-tauri/examples/native_print/uia.rs) searches only windows belonging to the test process or its WebView2 browser. It invokes only the visible Cancel button and checks that the preview disappears. The test never selects a printer or submits a job.

[Three file tests](../../apps/desktop/src-tauri/src/lib.rs) use a path with spaces and Unicode. They replace and reopen an existing ODT, reject a read-only target and reject an open target that denies delete sharing. The failures preserve the original bytes, edited model, dirty flag and save path, leaving no replacement file behind.

The [hosted Windows run](https://github.com/900Labs/900Word/actions/runs/52277551403) at `9d90f9200e` passed native editing, the three save cases, shortcut routing tests and two WebView2 print cancellations. The Windows Server 2025 runner reported WebView2 158.0.4370.61, the expected “Generated sheet one” and “Generated sheet two” at print time, two dismissals and a preserved dirty draft. This closes the automated dialog acceptance for F-014. The second shortcut was synthetic. A physical keyboard check, visual layout review and printer output are outside this result.

The [integrated job](https://github.com/900Labs/900Word/actions/runs/52278254506) at `3890ce72ef` repeated both native workflows and passed 396 Windows workspace tests. See [the evidence ledger](../RELEASE_EVIDENCE.md) for all three platforms.

## File selection and keyboard access

- The [supervised macOS check](../../apps/desktop/src-tauri/examples/native_workflow/native_selection.rs) saved and reopened one generated ODT through AppKit. After a later edit, the draft remained intact until Discard. The saved blocks matched and the ODT reader confirmed the bold text. When AppKit restored Documents instead of the temporary folder, the first attempt was canceled. The [reproduction steps](../QUALITY_GATE.md) now include verifying the exact directory.
- The [Linux chooser test](../../scripts/check-linux-choosers.py) canceled native Save As and Open, preserved Undo and Redo and saved and reopened a bold ODT in a private folder. The Rust check also decoded the written bytes. GTK intermittently logged a widget-realization warning during scripted Open. The completed runs verified the reopened content.
- The [accessibility check](../../scripts/check-linux-accessibility.py) found that reverse Tab could leave the draft choices and Escape could drop a collapsed caret. The corrected build passed focus, reverse and forward navigation, caret and selection checks through AT-SPI. See [accessibility](../ACCESSIBILITY.md) for reproduction.
- The Windows and Linux automated checks exercise the platform WebViews. Their synthetic keyboard events cannot establish physical keyboard or input method behavior. A live screen-reader session remains separate from the AT-SPI checks.

## ODT review boundaries

A [generated compatibility check](../COMPATIBILITY_TESTING.md#sprint-082-word-diagnostic) found that plain text after an ODT body span could inherit an insertion or deletion. The reader now closes the corresponding revision with the span. The regression test checks both an unmarked separator and an unmarked suffix. A fresh DOCX → ODT → reopen control retained the two expected revisions without including the space. The [Word Save As copy](../COMPATIBILITY_TESTING.md#sprint-082-word-diagnostic) also retained both changes, the comment, note, PNG and all nine cells. The contents and caption became ordinary text, the image alignment and column widths changed, and the page number became static.

## Follow-up

Use [the quality gate](../QUALITY_GATE.md) and [evidence ledger](../RELEASE_EVIDENCE.md) to reproduce results. Keep hands-on Windows checks, physical low-resource hardware, live assistive technology and signing deferred. Complete the [external office matrix](../COMPATIBILITY_TESTING.md) before making wider compatibility claims.
