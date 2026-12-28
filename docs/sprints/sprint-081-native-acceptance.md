# Sprint 081 — Native quit, printing and cross-platform acceptance

**Local implementation and acceptance, 28 December 2026.** The app and test code are at `de78a2d494` on top of `99b25d5c8b`. The [quality gate](../QUALITY_GATE.md) includes the reproduction commands. [Release evidence](../RELEASE_EVIDENCE.md) records the qualification boundary.

## F-003 · Protect drafts during normal macOS termination

The macOS application menu and Cmd-Q already used the Tauri exit guard. A normal Dock Quit can instead ask AppKit to terminate the application. Tao 0.35.3 supplies a delegate with a termination notification but no decision callback.

The [macOS plugin](../../apps/desktop/src-tauri/src/macos_termination.rs) adds the optional `applicationShouldTerminate:` method only to the expected delegate class when the method is absent. It leaves existing selectors untouched and refuses initialization on a mismatched runtime. [Sprint 089](sprint-089-release-readiness.md#hosted-verification-follow-up) replaced the optional runtime protocol lookup with a verified encoding from the AppKit bindings. Recheck this assumption on every Tauri or Tao update.

The callback cancels the initial AppKit request, brings the document forward and sends the existing Quit event. The editor drains queued input and offers Save, Discard or Cancel when needed. Approval exits through Tauri. A canceled chooser or rejected write leaves the draft open. No automatic backup or change to recovery retention is involved.

The [termination check](../../apps/desktop/src-tauri/examples/native_workflow/native_quit.rs) invoked `NSApplication.terminate` four times per case. Both cases covered Cancel, canceled Save As, failed Save and preserved Undo and Redo. Save and Quit produced the expected bold Unicode text in an ODT. Discard and Quit preserved an earlier file byte for byte. A separate [chooser check](../../apps/desktop/src-tauri/examples/native_workflow/native_dialogs.rs) canceled real Open and Save As sheets and compared the full Rust document before and after each.

This verifies ordinary AppKit termination on macOS 27.3 arm64. It does not simulate a physical Dock click or a system logout. The operating system may require a repeat logout or restart request. Force Quit, sudden loss of power and process termination can bypass application callbacks.

## F-014 · Cancel and repeat Print

- The [macOS preview](../../apps/desktop/src-tauri/src/printing.rs) serves each generated page once at a unique in-memory URL. The load callback can only signal readiness. A timed-out request cannot start a sheet or claim the next document. An AppKit completion callback releases the matching preview on cancellation or completion.
- Linux and Windows use [one script-disabled frame per request](../../apps/desktop/src/lib/printWorkflow.ts), wait for load and fonts, and release it on `afterprint`. Where that event is missing, the next successful request replaces the old frame.
- The [native print example](../../apps/desktop/src-tauri/examples/native_print/main.rs) prints a generated page through File → Print, changes the text and repeats via the shortcut. It checks both source pages and verifies that the dirty draft survives cancellation.
- On macOS, the example located two visible sheets and clicked Cancel on each. On Debian 12 arm64, the [isolated GTK driver](../../scripts/check-linux-print.py) observed two distinct Print windows under Xvfb and dismissed each with Escape. No print jobs were submitted. Windows WebView2 dialog acceptance remains open.

## Input and access

Escape restores the open menu's trigger. The read-only editor accepts focus. Workspace and ribbon tabs respect visual direction and keyboard navigation. Shortcuts and editing keys yield to input method composition. Supported tracked text changes defer synchronization until the final candidate, avoiding a spurious deletion for provisional text. A document action during an active tracked composition asks the writer to finish composing first. If an edit cannot be represented as a simple tracked text change, the final document is preserved without inventing review marks.

Mounted Chromium 151 and WebKit 26.5 probes used simulated desktop IPC. They covered Spanish and Arabic editor semantics, RTL keyboard navigation, large controls, high contrast, reduced motion and focus. A synthetic Japanese composition committed `日本語` in one tracked insertion, omitted the temporary `に` and reverted in one Undo. See [accessibility checks](../ACCESSIBILITY.md) for reproduction and device follow-up.

## Remaining acceptance

1. On a Windows desktop run the [native writing and interactive print checks](../QUALITY_GATE.md#native-print-cancellation). Confirm the two printed page texts and dismissal independently. The MSVC cross-check covers compilation only.
2. Run physical keyboard, input method, screen reader and native chooser checks on target devices. Recheck OS-level termination behavior without risking unsaved work.
3. Repeat the [performance measurement](../RELEASE_EVIDENCE.md) on declared low-resource hardware. Complete the [external office matrix](../COMPATIBILITY_TESTING.md) before making broader claims.
4. Review the hosted CI results when available. No branch protection, release or binary distribution change was made.
