# Sprint 078 — Protect the writing workflow

## Scope and decisions

A person opening a blank document must be able to type, format, save, reopen and decide what happens to an unsaved draft. The Rust session owns the document. Default style properties may be absent from serialized JSON. Both editor projection directions now handle that case. Svelte tracks replacement of the document and updates formatting controls, review counts and read-only state together.

## Deliverables

- Save, Discard and Cancel guard New, template loading, Open, Recent, Recover, window close and application Quit. Open asks for a source first. A canceled chooser makes no changes. Cancel is the default in the decision dialog.
- Pending ProseMirror DOM changes flush before commands drain. A canceled Save As or write error keeps the old draft, selection and undo history. This includes the case where a blur event deferred the last typed text.
- Save, recovery and templates check the same ODT limits before replacing a target or pruning older snapshots. The desktop limit is 32 MiB for the file and 32 MiB for total expanded bytes, with up to 256 entries and 8 MiB per entry. A recovery-list failure produces a separate warning after a successful save.
- Native Open rejects symlinks and non-regular files. Recovery operations also validate the recovery directory. An ODT opened with import warnings requires a different destination, including when a later Save As points back to the original within the same session.
- The [native workflow](../../apps/desktop/src-tauri/examples/native_workflow/main.rs) mounts the production frontend in the system WebView. The test substitutes temporary picker responses and exercises the application IPC, model and file writers. The [CI job](../../.github/workflows/ci.yml) runs it on macOS.

## Dependencies

The workspace uses ZIP 9.7.3 to retain Rust 1.88 support, Jiff for timestamps and Unicode normalization for counting. Existing RFC 3339 values are read as instants. The JSON and ODT tests preserve subseconds, while DOCX retains its whole-second export policy. Jiff maps an imported leap second to second 59. The desktop dependency updates include ProseMirror View, Svelte, devalue, Vitest and Vite 7.3.8. The Cargo Deny policy is unchanged.

## Validation

- Local macOS arm64 native run passed blank → type → bold → Save As → New → reopen, canceled Close and Quit, canceled and failed saves, read-only → writable, and PDF warnings. The harness independently reopens the bytes to check text and formatting.
- In Chromium and WebKit with simulated IPC, all seven routes passed each draft choice. The regression with pending Japanese text on immediate blur passed New, close, Quit, Save, Print and PDF. This exercises an outstanding DOM mutation, leaving live IME candidate selection for device testing.
- Rust tests covered five large PNGs reopening, a sixth refused, oversized XML refused before replacement, earlier files and recovery snapshots retained, and save success despite recovery enumeration failure.
- Run the [quality gate and native workflow](../QUALITY_GATE.md) after changes. Recheck the observer adapter on ProseMirror upgrades.

## Follow-ups

The macOS application menu and Cmd-Q route through the same guarded exit request. At this milestone, Dock Quit could bypass the guard. [Sprint 081](sprint-081-native-acceptance.md) added the ordinary AppKit termination callback and tested both final decisions. Save first or use the manual Autosave action. Test those paths and native file dialogs separately on each target platform. No automatic background copy of private documents was introduced.
