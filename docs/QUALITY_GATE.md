# Quality Gate

Run from repository root before opening a pull request:

```bash
./scripts/verify-local.sh
```

The [local verification script](../scripts/verify-local.sh) runs these checks in order.

- `npm ci` when dependencies are missing.
- `npm run verify:version`
- `npm run check`
- `npm run lint`
- `npm run test`
- `npm run build`
- `npm run budget:bundle`
- `npm run smoke:offline`
- `npm run scan:packages`
- `npm run sbom`
- `node --test scripts/release.test.mjs`
- `npm run smoke:performance`
- `cargo fmt --all -- --check`
- `cargo check --workspace --locked`
- `cargo test --workspace --locked`
- `cargo clippy --workspace --locked --all-targets -- -D warnings`
- `./scripts/verify-public-release.sh`
- `cargo audit` when `cargo-audit` is installed
- `cargo deny check` when `cargo-deny` is installed
- `npm audit --audit-level=high`

The [inventory checks](../scripts/backports.mjs) require the reviewed glib and Tao trees in the complete checkout and the extracted source. A registry fallback, duplicate, unexpected local source or changed tree fails the build. Follow the [backport procedure](../vendor/README.md) when updating them. Linux workspace tests cover Unicode string iteration, object lifetimes, boxed conversions, truncation and the error for an unavailable display.

The npm audit step requires access to an audit registry. [CI](../.github/workflows/ci.yml) installs and runs both Cargo tools. It also builds the committed source archive, verifies its checksums and compares the extracted and checkout inventories. The [release candidate gate](../scripts/verify-release-candidate.sh) requires both tools and a clean Git checkout before and after the checks. See the [runbook](RELEASE.md) for the local rehearsal.

`cargo test --workspace --locked` includes bootstrap security smoke tests for disabled telemetry, no frontend startup network primitives, and no default shell capability. `npm run smoke:offline` repeats the source and capability scan as a release hardening gate. It is not a packet-level runtime monitor.

Sprint 008 hardening scripts:

- `scripts/check-bundle-size.sh` enforces the initial desktop build-output budget.
- `scripts/scan-package-artifacts.mjs` scans built package directories when present.
- `scripts/generate-sbom.mjs` writes `target/sbom/900word-sbom.json`.
- `scripts/performance-smoke.sh` records build-output size and export/ODT smoke timings.

Manual compatibility evidence:

- Use [Compatibility Testing](COMPATIBILITY_TESTING.md) before making public claims about Microsoft Word, Google Docs, LibreOffice, or ONLYOFFICE behavior.
- Generate the broad placeholder sample with `cargo run -p word-fixtures --example generate_compatibility_artifacts -- target/compatibility` when preparing manual compatibility evidence.
- Unit, golden, and package tests are required but are not enough to claim external office-suite compatibility.
- Keep compatibility artifacts out of Git and use generated or sanitized placeholder documents only.

## Native editing workflow

After a clean `npm ci`, run these commands from the repository root in a graphical desktop session.

```bash
npm run build
cargo run --locked -p nine-hundred-word --features tauri/custom-protocol --example native_workflow
```

The example embeds the current frontend, substitutes temporary chooser results, and drives the real WebView, Tauri IPC and native codecs. It checks blank startup, bold text, insertion of a formatted date in the footer, Close and Quit cancellation, failed and canceled saves, ODT reopen, read-only transitions, pending deletions and PDF warnings. The standard run checks both the Rust fields and the tokens shown in Settings. Look for `formattedFooterRestored` and `evenRegionsRestored` after toggling the even-page controls, applying the changes, undoing and redoing them, then saving and reopening the ODT. CI runs it on macOS, Linux and [Windows](../.github/workflows/windows-acceptance.yml) independently of the portable local gate.

Check the separate everyday draft for `everydayDraftRestored`. The probe uses Find and Replace All on Insert, undoes and redoes the replacement, cancels and inserts a footnote, inserts a page break, continues a numbered list and fills a 2 × 2 table. It compares the visible editor with the Rust model after reopening. An independent decoder checks the saved ODT on disk. Follow [the keyboard checklist](ACCESSIBILITY.md#everyday-editing-checks) with actual key input too.

In the same workflow, verify `contentsDraftRestored`, `sessionHistoryRestored` and `trackedChangeReviewed`. The WebView edits a generated contents entry, records a deletion and saves an ODT. After reopen, the session history starts empty. A heading edit creates a restorable entry. Undo the restore, refresh the contents, undo the refresh, accept the deletion and undo that acceptance. The probe then adds ten edits and uses Down to reach the oldest revision. Check `oldestRevisionVisible` to verify the list scrolls above the buttons. Rust reads the saved ODT separately to check the label, target and pending change. Run the [Writer checks](COMPATIBILITY_TESTING.md#sprint-087-contents-and-review) separately with actual converted copies.

Check `pastePreviewApplied`, `trackedPasteReviewed` and `trackedDropRecorded` as well. The native example tests a blank line, focus and Undo in the preview, separate external and copied drop identities, and recorded replacement through disk ODT, Accept, Reject and Undo. These use generated WebView events. Follow the [transfer checklist](ACCESSIBILITY.md#paste-drag-and-keyboard-review) and run [Writer Update Index](COMPATIBILITY_TESTING.md#sprint-088-writer-update-index) separately.

Append `-- --minimum-layout-test` to run the workflow at the configured minimum window size. Both Start and the blank Home editor must expose at least 200 pixels of vertical workspace. The standard run also checks that typing can begin immediately, Find returns focus on Escape, Enter and Backspace split and join a paragraph, and editing a note can be undone.

On macOS, run `cargo test --locked -p nine-hundred-word --lib macos_termination` to verify typed callback registration and refusal to replace an existing method. Then append `-- --quit-test` to the `native_workflow` example command for two isolated AppKit termination cases. The file chooser observer starts when the edited draft is ready. Allow the main thread up to 15 seconds for a cold panel inspection. Append `-- --dialogs-test` separately to cancel the real Open and Save As sheets. Both use generated drafts. The earlier `-- --preview` diagnostic checks only the initial print request.

For a supervised macOS check, append `-- --selection-test` instead. It refuses to run when `CI` is set. Allow up to two minutes per sheet and wait for the terminal to show the generated folder before responding.

1. In Save As, verify the displayed folder matches the temporary `native-chooser` directory. AppKit can restore a previous folder. Use Shift+Command+G with the printed path if needed. Leave `Untitled Document.odt` unchanged and click Save.
2. In Open, verify the same directory and select the file just created. Cancel on any unexpected prompt or location. The test only accepts this generated file.
3. The probe adds an unsaved edit between the two actions, verifies the draft decision and discards only that test edit. Require `savedBlocksRestored` and the independent ODT decoding check for bold text.

For a diagnostic pause at the blank editor, set `WORD_MEASURE_IDLE=1` when running the standard workflow. The native process prints the beginning and end of a two-second interval for external memory sampling. Its elapsed times measure the test harness and include polling.

### Native print cancellation

Build the frontend as above and run the following command at the root.

```bash
cargo build --locked -p nine-hundred-word --features tauri/custom-protocol --example native_print
```

- On macOS run `target/debug/examples/native_print`. The example locates the attached sheet in its own preview, checks the page text, clicks Cancel and waits for that preview to disappear.
- On Linux run `python3 scripts/check-linux-print.py target/debug/examples/native_print` with D-Bus, Xvfb, xauth and xdotool installed. The driver creates a private display and session, restricts GTK to file output, and dismisses each Print dialog with Escape.
- On an English Windows desktop, run `cargo run --locked -p nine-hundred-word --features tauri/custom-protocol --example native_print -- --auto-cancel`. The test looks for a visible Print dialog in its own application or WebView2 browser process, invokes only Cancel and verifies dismissal. The second request uses a synthetic shortcut. Both frames must report the expected content at `beforeprint` and complete `afterprint`.
- For a separate hands-on Windows check, omit `-- --auto-cancel` and use an interactive terminal. Inspect the preview for “Generated sheet one” without editor controls, click **Cancel**, then type the line into the terminal. Focus the edited document, press **Ctrl+P** yourself and repeat with “Generated sheet two”. Confirm the first text is gone. Stop the test if a preview is missing or incorrect.

Keep the test focused on the generated draft. Do not select a printer, submit a job or save a PDF. The first request comes from File → Print and the second from the keyboard shortcut. The test checks that dismissal preserves the unsaved draft. Record the OS, WebView version, revision and any unexpected dialog behavior in [the acceptance record](sprints/sprint-082-windows-acceptance.md).

### Native Linux chooser and accessibility checks

After building the UI, install the [Linux CI prerequisites](../.github/workflows/ci.yml). Use the system Python with PyGObject and AT-SPI bindings. The tests launch isolated X11 sessions with temporary profiles and generated text.

```bash
cargo build --locked -p nine-hundred-word --features tauri/custom-protocol --example native_choosers --bin nine-hundred-word
python3 scripts/check-linux-choosers.py target/debug/examples/native_choosers
/usr/bin/python3 scripts/check-linux-accessibility.py target/debug/nine-hundred-word
```

The chooser test cancels Save As and Open, verifies the draft and Undo history, then saves and reopens a formatted ODT. Wait for the editor to leave its busy state after Undo and Redo. Visible formatting can change before the file state refresh finishes. On X11 the driver retries a window search up to twice if a transient window disappears during `X_QueryTree`. A failed search never counts as dismissal. The accessibility test uses XTest and reads the native AT-SPI tree to verify the dialog description, focus, Tab order, caret and selection. Spoken screen-reader output requires a separate check.

### Additional source checks

Run `cargo +1.88.0 test --locked --workspace` for the Rust compatibility floor. Use `cargo clippy --locked --workspace --all-targets -- -D warnings` to include tests and examples. A clean candidate requires `npm run verify:release-candidate` with both Cargo audit tools available for full local coverage.
