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

The example embeds the current frontend, substitutes temporary chooser results, and drives the real WebView, Tauri IPC and native codecs. It checks blank startup, bold text, Close and Quit cancellation, failed and canceled saves, ODT reopen, read-only transitions, pending deletions and PDF warnings. A new macOS CI job runs it independently of the portable local gate.

On macOS, append `-- --preview` to the Cargo command to request a print preview of generated text. This diagnostic exits without submitting a job. Verify the preview contents, cancel button, repeat printing, operating system file chooser and system termination separately.

Run `cargo +1.88.0 test --locked --workspace` for the Rust compatibility floor. Use `cargo clippy --locked --workspace --all-targets -- -D warnings` to include tests and examples. A clean candidate requires `npm run verify:release-candidate` with both Cargo audit tools available for full local coverage.
