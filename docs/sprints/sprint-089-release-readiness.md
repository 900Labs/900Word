# Sprint 089 · Prepare the v0.2.0 source release

## Goal

Give developers and early testers a verifiable source distribution. Keep the original document safe, explain the limits of exchanging reviewed drafts and distinguish automated checks from hands-on use. The [release notes](../releases/v0.2.0.md) summarize the changes since v0.1.0.

## Changes

- About shows the desktop package version. Check the English, Spanish and Arabic labels at the minimum window size. The version check compares manifests, lockfiles, Rust workspace members, Tauri and the visible binding. It also checks a supplied tag and tag event metadata.
- Require a clean checkout before and after the [release gate](../../scripts/verify-release-candidate.sh). Require both Cargo audit tools. Run the locked Rust checks, including tests and examples under strict Clippy.
- Rehearse the source archive in CI. Generate the dependency inventory from the extracted commit, compare it with the checkout inventory and verify SHA-256 for both downloads. The inventory includes project version and counts the npm workspace package once.
- Keep publication separate from the [read-only Release workflow](../../.github/workflows/release.yml). Follow the [runbook](../RELEASE.md) for merge, tag and publication evidence.

## Dependency review

On 28 December 2026 the default branch at `1f5d58ca2d` had 16 open Dependabot alerts. Comparing the affected ranges with [npm](../../package-lock.json) and [Cargo](../../Cargo.lock) shows that the candidate excludes 15, including the critical and high findings. GitHub evaluates the default branch again after merge. No alert was dismissed.

| Package | Locked version | Alerts on main | Inside affected ranges here |
| --- | --- | ---: | ---: |
| vite | 7.3.8 | 6 | 0 |
| @vitest/mocker | 4.1.12 | 2 | 0 |
| vitest | 4.1.12 | 1 | 0 |
| devalue | 5.9.4 | 3 | 0 |
| source-map-js | 1.3.0 | 1 | 0 |
| esbuild | 0.28.2 | 1 | 0 |
| cookie | 0.18.3 | 1 | 0 |
| glib | 0.18.5 | 1 | 1 |

The local npm audit reported zero vulnerabilities. Cargo audit reported nine allowed warnings, seven for maintenance and two for unsound code. This sprint leaves the existing audit policy in place. The two Linux issues need a release review.

- **glib 0.18.5.** The affected string iterator can yield invalid references. GTK 0.18.2 and webkit2gtk 2.0.2 use the 0.18 line. The fix starts in 0.20.0. [RustSec RUSTSEC-2024-0429](https://rustsec.org/advisories/RUSTSEC-2024-0429.html) A source search found no use of `array_iter_str` or `VariantStrIter` outside glib in the app or the locked crate sources. Runtime exposure remains uncertain.
- **Tao 0.35.3.** A new X11 display connection can fail while obtaining a display handle. This can crash the process and lose unsaved work. The advisory lists a fix in 0.37.2. [RustSec RUSTSEC-2026-0717](https://rustsec.org/advisories/RUSTSEC-2026-0717.html) The Linux Save As and export path uses tauri-plugin-dialog 2.7.1, which sets a parent window. A working X11 session exercises the success path only. tauri-runtime-wry 2.11.3 selects Tao 0.35.

Both fixes fall outside the locked dependency ranges. Review the residual risk explicitly before tagging. Plan the desktop dependency upgrade separately and recheck Rust 1.88 support, Linux file dialogs and macOS draft protection on quit. Reconcile hosted alerts again on the reviewed merge.

## Hosted verification follow-up

The [first PR run](https://github.com/900Labs/900Word/actions/runs/52349941815) exposed three differences from local checks.

- Hosted Rust 1.101 rejects the deprecated atomic update when Clippy treats warnings as errors. Use a checked compare-and-exchange loop to reserve Undo IDs on both Rust 1.88 and current stable. An exhaustion test protects against recycling a stale ID. The DOCX parser uses equivalent early returns for field switches and character references. Removing the unused `anyhow` workspace declaration leaves the lockfile unchanged.
- Windows passed both print cancellations and the workspace tests. The native editing probe tried to edit contents while the preceding action could still be updating file state. Wait for an interactive control and completed mutations before the next action. Keep the title, label, link and Undo assertions.
- Ubuntu passed editing, printing, GTK file cancellation and selection. Its AT-SPI session timed out waiting for the editor after startup. Wait for the enabled **Blank document** button, activate it through AT-SPI and check [Ctrl+N, focus and selection](../ACCESSIBILITY.md#sprint-082-native-linux-checks) after typing.

The [second Ubuntu run](https://github.com/900Labs/900Word/actions/runs/52351548054/job/161920215352) timed out after starting the new document. Local reproduction on the matching Ubuntu packages showed a role difference. The same application on Debian exposed an entry. Ubuntu exposed an embedded control with both declared and computed textbox roles. The probe now checks [the exact attributes and behavior](../ACCESSIBILITY.md#sprint-082-native-linux-checks) on that path. The [Windows rerun](https://github.com/900Labs/900Word/actions/runs/52351548054/job/161920215743) passed the full editing workflow, both print cancellations and 518 workspace tests. WebView2 still logged shutdown error 1412.

## Acceptance and handoff

The [evidence ledger](../RELEASE_EVIDENCE.md#sprint-089-source-candidate) records the generated Writer cycles, revision behavior, usability and platform checks. Keep release PR results and final tagged hashes with the revision they describe. A candidate archive changes when the squash merge changes its commit ID.

Hold the tag for a reviewed merge, clean rerun, decision on the Linux risks and release authorization. Signing, installers, hands-on Windows testing and older physical hardware remain outside this source sprint.
