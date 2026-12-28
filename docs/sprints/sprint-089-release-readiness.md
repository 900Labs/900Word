# Sprint 089 · Prepare the v0.2.0 source release

## Release outcome

[PR 76](https://github.com/900Labs/900Word/pull/76) merged at [626b93941d](https://github.com/900Labs/900Word/commit/626b93941deb2ba4795eec15f5080bbf0e83eae7). [v0.2.0](https://github.com/900Labs/900Word/releases/tag/v0.2.0) shipped as source with an inventory and checksums. The [post-release audit](../AUDIT-v0.2.0.md) repeated the checks and found gaps outside the original samples. The [next three sprints](../ROADMAP.md#proposed-sprints-090-to-092) are proposed.

## Goal

Give developers and early testers a verifiable source distribution. Keep the original document safe, explain the limits of exchanging reviewed drafts and distinguish automated checks from hands-on use. The [release notes](../releases/v0.2.0.md) summarize the changes since v0.1.0.

## Changes

- About shows the desktop package version. Check the English, Spanish and Arabic labels at the minimum window size. The version check compares manifests, lockfiles, Rust workspace members, Tauri and the visible binding. It also checks a supplied tag and tag event metadata.
- Require a clean checkout before and after the [release gate](../../scripts/verify-release-candidate.sh). Require both Cargo audit tools. Run the locked Rust checks, including tests and examples under strict Clippy.
- Rehearse the source archive in CI. Generate the dependency inventory from the extracted commit, compare it with the checkout inventory and verify SHA-256 for both downloads. The inventory includes project version and counts the npm workspace package once.
- Keep publication separate from the [read-only Release workflow](../../.github/workflows/release.yml). Follow the [runbook](../RELEASE.md) for merge, tag and publication evidence.

## Dependency review

On 28 December 2026 the default branch at `1f5d58ca2d` had 16 open Dependabot alerts. Comparing the affected ranges with [npm](../../package-lock.json) and [Cargo](../../Cargo.lock) shows that the original candidate excludes 15, including the critical and high findings. GitHub evaluates the default branch again after merge. No alert was dismissed.

| Package | Locked version | Alerts on main | Original versions in range |
| --- | --- | ---: | ---: |
| vite | 7.3.8 | 6 | 0 |
| @vitest/mocker | 4.1.12 | 2 | 0 |
| vitest | 4.1.12 | 1 | 0 |
| devalue | 5.9.4 | 3 | 0 |
| source-map-js | 1.3.0 | 1 | 0 |
| esbuild | 0.28.2 | 1 | 0 |
| cookie | 0.18.3 | 1 | 0 |
| glib | 0.18.5 | 1 | 1 |

Before the backports, npm audit reported zero vulnerabilities and Cargo audit reported nine warnings. Two concerned unsound code in the Linux desktop stack. The [local backports](../../vendor/README.md) keep the existing version numbers and Rust 1.88 support. The table compares version ranges only.

- **glib 0.18.5** supplies the GTK and WebKit bindings. Its string iterator now passes a mutable output pointer using the [gtk-rs correction](https://github.com/gtk-rs/gtk-rs-core/pull/1343). [RUSTSEC-2024-0429](https://rustsec.org/advisories/RUSTSEC-2024-0429.html)
- **Tao 0.35.3** supplies the native window and event loop. Opening a separate X11 connection can fail, including during Save As or export. Check the connection before requesting a screen or root window and return an unavailable handle where supported. [RUSTSEC-2026-0717](https://rustsec.org/advisories/RUSTSEC-2026-0717.html)

The audit policy is unchanged. Cargo audit now reports seven maintenance warnings for `chrono`, `proc-macro-error` and five `unic-*` packages. Registry checks can skip local sources. The [inventory check](../../scripts/backports.mjs) verifies the two source trees in the checkout and archive. Keep monitoring upstream and replace these copies when compatible fixed versions are available. Retest the compiler floor, Linux dialogs, the macOS termination delegate and WebView2 cleanup on upgrade.

The first Rust scan of the bundled library reported seven findings. Several traces connected unrelated concrete types through generic conversion traits. For example, the charset output converts to a string and the file error output converts to a GLib error. Neither conversion dispatches to a GObject or to the boxed unit-test type. The UUID validator returns a boolean. We found no path from it to a log level. The [source changes](../../vendor/README.md) check the relevant pointers, preserve the terminator before dropping a removed value and omit raw values from the diagnostic. Moving the derived test type into the workspace reproduced the same scanner trace. The consumer tests now register a dedicated type explicitly and check the domain, code, message and ownership of a concrete boxed GLib error.

## Hosted verification follow-up

The [first PR run](https://github.com/900Labs/900Word/actions/runs/52349941815) exposed three differences from local checks.

- Hosted Rust 1.101 rejects the deprecated atomic update when Clippy treats warnings as errors. Use a checked compare-and-exchange loop to reserve Undo IDs on both Rust 1.88 and current stable. An exhaustion test protects against recycling a stale ID. The DOCX parser uses equivalent early returns for field switches and character references. Removing the unused `anyhow` workspace declaration leaves the lockfile unchanged.
- Windows passed both print cancellations and the workspace tests. The native editing probe tried to edit contents while the preceding action could still be updating file state. Wait for an interactive control and completed mutations before the next action. Keep the title, label, link and Undo assertions.
- Ubuntu passed editing, printing, GTK file cancellation and selection. Its AT-SPI session timed out waiting for the editor after startup. Wait for the enabled **Blank document** button, activate it through AT-SPI and check [Ctrl+N, focus and selection](../ACCESSIBILITY.md#sprint-082-native-linux-checks) after typing.

The [second Ubuntu run](https://github.com/900Labs/900Word/actions/runs/52351548054/job/161920215352) timed out after starting the new document. Local reproduction on the matching Ubuntu packages showed a role difference. The same application on Debian exposed an entry. Ubuntu exposed an embedded control with both declared and computed textbox roles. The probe now checks [the exact attributes and behavior](../ACCESSIBILITY.md#sprint-082-native-linux-checks) on that path. The [Windows rerun](https://github.com/900Labs/900Word/actions/runs/52351548054/job/161920215743) passed the full editing workflow, both print cancellations and 518 workspace tests. WebView2 still logged shutdown error 1412.

The [Arm macOS job](https://github.com/900Labs/900Word/actions/runs/52352905052/job/161924907235) was cancelled without an available runner. Keep the editing, Quit, print and file dialog checks on hosted macOS 15 Intel and run them locally on Apple silicon. The Windows build script now selects the resource filename emitted by the host compiler. Native MinGW remains unverified.

A later [Linux workflow](https://github.com/900Labs/900Word/actions/runs/52362052430/job/161956243990) dismissed both GTK dialogs but timed out before confirming Save As. The chooser probe now waits for the busy guard to release after formatting, Undo and Redo. The outer timeout allows the WebView to identify the failed step first. All four dialog interactions and the draft and history assertions remain required.

On [macOS 15.8.3 Intel](https://github.com/900Labs/900Word/actions/runs/52362052430/job/161956244060) the app stopped during startup because the Objective-C runtime lacked the optional delegate protocol metadata. The [termination plugin](../../apps/desktop/src-tauri/src/macos_termination.rs) uses the AppKit bindings to encode the method types and verifies the registered selector. It still requires the expected Tao class and an unused selector. Exercise the native Quit paths on Intel and Apple silicon.

The [next Intel run](https://github.com/900Labs/900Word/actions/runs/52364054251/job/161963321424) passed startup, Quit and print, then timed out waiting for the test window’s attached file sheet. Start the observer after the draft reaches the backend and the editor is ready. Wait for the main thread within the existing overall time limit. The test still checks the exact sheet class and owner, dismissal, unchanged draft, Undo and Redo.

## Review corrections

- Preserve intentionally blank native ODT cover regions from v0.1.0 while retaining Writer inheritance. Exclude spans with directly hidden character styles before processing annotations and revision ranges. Warn and protect the original. See [format limits](../FILE_FORMATS.md).
- Ask before desktop DOCX export drops paragraph-break tracking. Include pending deletions in the same confirmation, with Cancel focused. Check the [sharing guidance](../PRIVACY.md#before-sharing-an-odt).

## Acceptance and handoff

The [evidence ledger](../RELEASE_EVIDENCE.md#sprint-089-source-candidate) records the generated Writer cycles, revision behavior, usability and platform checks. Keep release PR results and final tagged hashes with the revision they describe. A candidate archive changes when the squash merge changes its commit ID.

Verify all checks and rerun the clean gate after the squash merge before tagging. Signing, installers, hands-on Windows testing and older physical hardware remain outside this source sprint.
