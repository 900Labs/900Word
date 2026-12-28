# Quality Gate

Run from repository root before opening a pull request:

```bash
./scripts/verify-local.sh
```

The [local verification script](../scripts/verify-local.sh) runs these checks in order.

- `npm install` when dependencies are missing.
- `npm run verify:version`
- `npm run check`
- `npm run lint`
- `npm run test`
- `npm run build`
- `npm run budget:bundle`
- `npm run smoke:offline`
- `npm run scan:packages`
- `npm run sbom`
- `npm run smoke:performance`
- `cargo fmt --all -- --check`
- `cargo check --workspace`
- `cargo test --workspace`
- `cargo clippy --workspace -- -D warnings`
- `./scripts/verify-public-release.sh`
- `cargo audit` when `cargo-audit` is installed
- `cargo deny check` when `cargo-deny` is installed
- `npm audit --audit-level=high`

The npm audit step requires access to an audit registry. [CI](../.github/workflows/ci.yml) installs and runs both Cargo tools.

`cargo test --workspace` includes bootstrap security smoke tests for disabled telemetry, no frontend startup network primitives, and no default shell capability. `npm run smoke:offline` repeats the source and capability scan as a release hardening gate. It is not a packet-level runtime monitor.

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

The example embeds the current frontend, substitutes temporary chooser results, and drives the real WebView, Tauri IPC and native codecs. It checks blank startup, bold text, Close and Quit cancellation, failed and canceled saves, ODT reopen, read-only transitions, pending deletions and PDF warnings. The CI matrix runs it in macOS, Linux and Windows jobs independently of the portable local gate.

On macOS, append `-- --quit-test` to the Cargo command for two isolated AppKit termination cases. Append `-- --dialogs-test` separately to cancel the real Open and Save As sheets. Both use generated drafts. The earlier `-- --preview` diagnostic checks only the initial print request.

For a diagnostic pause at the blank editor, set `WORD_MEASURE_IDLE=1` when running the standard workflow. The native process prints the beginning and end of a two-second interval for external memory sampling. Its elapsed times measure the test harness and include polling.

### Native print cancellation

Build the frontend as above and run the following command at the root.

```bash
cargo build --locked -p nine-hundred-word --features tauri/custom-protocol --example native_print
```

- On macOS run `target/debug/examples/native_print`. The example locates the attached sheet in its own preview, checks the page text, clicks Cancel and waits for that preview to disappear.
- On Linux run `python3 scripts/check-linux-print.py target/debug/examples/native_print` with D-Bus, Xvfb, xauth and xdotool installed. The driver creates a private display and session, restricts GTK to file output, and dismisses each Print dialog with Escape.
- On Windows run `.\target\debug\examples\native_print.exe` from an interactive terminal. Inspect the first dialog for “Generated sheet one”, click **Cancel**, then press Enter in the terminal. Repeat with “Generated sheet two”. Confirm both actual dialogs appeared and the new text replaced the old. Terminal confirmation alone does not establish a successful dialog check.

Keep the test focused on the generated draft. Do not select a printer, submit a job or save a PDF. The first request comes from File → Print and the second from the keyboard shortcut. The test checks that dismissal preserves the unsaved draft. Record the OS, WebView version, revision and any unexpected dialog behavior in [the acceptance record](sprints/sprint-081-native-acceptance.md).

### Additional source checks

Run `cargo +1.88.0 test --locked --workspace` for the Rust compatibility floor. Use `cargo clippy --locked --workspace --all-targets -- -D warnings` to include tests and examples. A clean candidate requires `npm run verify:release-candidate` with both Cargo audit tools available for full local coverage.
