# Release Evidence

This document defines the public-safe evidence flow for the `v0.2.0` source release.

A tagged source file cannot contain the exact commit SHA of the commit that contains that file. Do not try to fill concrete release identifiers inside source files that are included in the same tag. The tagged source should contain validation instructions, release boundaries, and public-safe templates only.

Concrete release evidence belongs in GitHub release notes or a later public-safe evidence update after the value exists.

Do not record local computer paths, hostnames, personal names, private documents, screenshots, account identifiers, cloud URLs, private endpoints, generated package outputs, or machine-specific notes.

## In-Source Validation Boundary

These rows describe what must be true for the `v0.2.0` source release. They are intentionally not filled with concrete run IDs or commit SHAs in the tagged source.

| Gate | Required Boundary | Concrete Evidence Location |
| --- | --- | --- |
| Tag target commit SHA | Must identify the merged release commit before creating `v0.2.0` | GitHub release notes or post-release evidence update |
| Release PR | Must be merged with required CI passing before tag | GitHub release notes or post-release evidence update |
| Required CI run | Must pass for the release PR or final release commit before tag | GitHub release notes or post-release evidence update |
| Version consistency | `npm run verify:version -- --tag v0.2.0` must pass before tag | Release PR, GitHub release notes, or post-release evidence update |
| Frontend check | `npm run check` must pass before tag | Release PR, GitHub release notes, or post-release evidence update |
| Frontend lint | `npm run lint` must pass before tag | Release PR, GitHub release notes, or post-release evidence update |
| Frontend tests | `npm run test` must pass before tag | Release PR, GitHub release notes, or post-release evidence update |
| Public source scan | `./scripts/verify-public-release.sh` must pass before tag | Release PR, GitHub release notes, or post-release evidence update |
| Release-candidate gate | `npm run verify:release-candidate` must pass from a clean tag-ready checkout before tag | GitHub release notes or post-release evidence update |
| Release workflow run | Must complete after tag push before publishing the final release page | GitHub release notes or post-release evidence update |
| Source archive artifact | Must be produced by the release workflow after tag push | GitHub release notes or post-release evidence update |
| Source archive SHA-256 | Must come from `SHA256SUMS.txt` after release workflow completion | GitHub release notes or post-release evidence update |
| SBOM artifact | Must be produced by the release workflow after tag push | GitHub release notes or post-release evidence update |
| SBOM SHA-256 | Verify both entries of `SHA256SUMS.txt` against the downloaded artifacts | GitHub release notes or post-release evidence update |
| Dependency review | Reconcile hosted alerts and review the [Linux backports](sprints/sprint-089-release-readiness.md#dependency-review) | Release PR and post-merge check |
| Compatibility evidence status | Must remain `not-run` unless generated or sanitized placeholder evidence supports a narrower claim | GitHub release notes or post-release evidence update |
| Binary package status | Must remain `out-of-scope-for-v0.2.0` | GitHub release notes or post-release evidence update |

## External Evidence Template

Use this table in GitHub release notes, a release issue, or a later evidence update. Do not fill it inside the tagged source commit that it describes. Record command names and public-safe pass/fail status only.

| Command | Commit | Result | Public-Safe Notes |
| --- | --- | --- | --- |
| `npm run verify:version -- --tag v0.2.0` | `<commit-sha>` | `<pass-or-fail>` | `<notes>` |
| `npm run check` | `<commit-sha>` | `<pass-or-fail>` | `<notes>` |
| `npm run lint` | `<commit-sha>` | `<pass-or-fail>` | `<notes>` |
| `npm run test` | `<commit-sha>` | `<pass-or-fail>` | `<notes>` |
| `git diff --check` | `<commit-sha>` | `<pass-or-fail>` | `<notes>` |
| `./scripts/verify-public-release.sh` | `<commit-sha>` | `<pass-or-fail>` | `<notes>` |
| `npm run verify:release-candidate` | `<commit-sha>` | `<pass-or-fail>` | `<clean-checkout-required>` |

## Compatibility Evidence Status

Source-only `v0.2.0` may ship with external applications marked `not-run` if public wording avoids broad compatibility claims. Do not upgrade any row to `pass` or `degraded-documented` in GitHub release notes or a post-release evidence update without generated or sanitized placeholder evidence from the release candidate commit.

| Application | Format Scope | Evidence Status | Evidence Reference | Notes |
| --- | --- | --- | --- | --- |
| LibreOffice Writer | `.odt`, `.docx`, `.pdf`, `.html` | `<not-run>` | `<artifact-or-run-id>` | `<public-safe-notes>` |
| Microsoft Word | `.docx`, `.pdf` | `<not-run>` | `<artifact-or-run-id>` | `<public-safe-notes>` |
| Google Docs | `.docx`, `.html`, `.pdf` | `<not-run>` | `<artifact-or-run-id>` | `<public-safe-notes>` |
| ONLYOFFICE Desktop Editors | `.docx`, `.odt`, `.pdf` | `<not-run>` | `<artifact-or-run-id>` | `<public-safe-notes>` |

See [Compatibility Testing](COMPATIBILITY_TESTING.md) for the fixture requirements, accepted result values, and privacy rules.

## Binary Evidence Boundary

Binary package evidence is intentionally deferred for `v0.2.0`. Do not add package-test run IDs, installer checksums, package screenshots, notarization records, signing identities, package provenance claims, or runtime network-monitoring evidence to this source-release ledger unless a later scoped release sprint changes the release model.

## Sprint 089 source candidate

This 28 December 2026 rehearsal used the application and tooling at `382c992d7c` before the release documentation update. Record the PR revision, hosted checks, review decision and any later reruns on the PR. Regenerate artifacts from the approved merge. [Release procedure](RELEASE.md)

| Check | Result and scope |
| --- | --- |
| Clean macOS arm64 checkout, Rust 1.92.0 and Node 22.22.3 | `npm ci` and `npm run verify:release-candidate` passed. 535 Rust tests, 305 frontend tests, three release tests and strict all-target Clippy passed. The ordinary Rust run skips 11 cases requiring external files. |
| Build and inventory | The build totals 674,295 bytes. Vite still warns about the 603,497-byte JavaScript asset, within the project budget. The inventory covers 459 Cargo and 128 npm records with version and license metadata. See the [dependency review](sprints/sprint-089-release-readiness.md#dependency-review) for nine Cargo warnings. |
| Office fixtures | All 11 external cases passed separately, plus the Writer visual DOCX variant. The generated inputs reproduced byte for byte. The Word 16.118.1 cases reuse earlier saved copies. No new Word, Google Docs or ONLYOFFICE run. |
| ODT in LibreOfficeDev 26.8.0.0.alpha0 `2c87e51e` | Six generated documents covered ten pages. Compare the original with Writer Save As, the 900Word resave and another Writer save. Layout text and 30 page comparisons at 144 dpi matched across these examples. Rendered equality cannot establish preservation of editable fields or revisions. |
| [Update Index](COMPATIBILITY_TESTING.md#sprint-088-writer-update-index) | Both the macOS development build and Debian Writer 7.4.7.2 updated the two generated samples. Three heading links reopened. Writer retained the title and replaced the curated entries. Four expected import warnings still protect the original. Check Accept and Reject in 900Word before exchange. |
| Native macOS | Normal and minimum workflows passed. Separate AppKit Quit and real Open and Save As cancellations passed. The regular workflow substitutes chooser results and independently decodes saved ODT. |
| Debian 12 arm64, WebKitGTK 2.50.6 under Xvfb | 394 portable tests passed with 11 optional cases skipped. Normal and minimum native workflows, GTK Open and Save As cancellation and confirmation, bold ODT reopen and About version passed. No Clippy or AT-SPI results from this image. |
| Scripted usability | 62 task and configuration cases passed in Chromium 151 and WebKit 26.5, including typing, Undo, paste, drop, review, contents navigation and About. English, Spanish and Arabic About fit at 760 × 560 and 1200 × 800. The Arabic Help menu still uses an English fallback. The harness simulates desktop IPC, clipboard and drop events. |

The [first hosted run](sprints/sprint-089-release-readiness.md#hosted-verification-follow-up) led to changes in the Rust checks, Undo ID allocation and native probes. The figures above describe the initial rehearsal. Use [PR 76](https://github.com/900Labs/900Word/pull/76) for the latest candidate results and check its head SHA before using any counts.

At `e2af728527` the clean macOS gate and extracted archive passed 536 Rust, 305 frontend and three release tests. The external cases passed separately. All 267 archive files matched the commit, including executable permissions. Both native Mac print previews showed the expected text and closed on Cancel. Debian arm64 passed 395 portable tests and the chooser and accessibility checks. GTK logged a widget assertion during chooser dismissal. Both document checks and the draft history assertions passed.

During [PR 76](https://github.com/900Labs/900Word/pull/76) review, four optimized glib iterator and GIO tests passed on macOS and Linux arm64. The display guard was checked with an unavailable connection as a unit test. The regression checks avoid disrupting a live display. Both local library sources are pinned in the [release inventory](../scripts/backports.mjs).

A v0.1.0 ODT with a blank cover retained the expected first and second page text after conversion. Chromium and WebKit with simulated desktop commands exercised Cancel and Continue for DOCX paragraph revisions, including combined deletion warnings, Spanish and Arabic. Cancellation issued no file command.

Hands-on Windows, physical older computers, human screen-reader sessions and signed packages remain unverified for this candidate. See the [compatibility matrix](COMPATIBILITY_TESTING.md) and [keyboard checklist](ACCESSIBILITY.md) for additional manual coverage.

## Unreleased stabilization evidence — 28 December 2026

This entry supplements the v0.1.0 record. It describes local validation of Sprints 078–080. There is no new release tag, installer or hosted run tied to these results.

| Check | Evidence | Limit |
| --- | --- | --- |
| [Local gate](QUALITY_GATE.md) | 412 Rust tests, 211 frontend tests, build, size budget, source scans, Clippy, SBOM, Cargo audit, Cargo Deny and npm audit passed on macOS arm64 | Nine allowed informational Cargo warnings. No application exploitability claim. |
| [Native workflow](../apps/desktop/src-tauri/examples/native_workflow/main.rs) | System WebView, real document commands, ODT save and reopen, canceled Close and Quit, failed saves, PDF disclosure and substitutions passed | Synthetic chooser paths. The original 080 run left AppKit termination open for Sprint 081. |
| Compatibility sample | Generated ODT, DOCX and HTML converted with LibreOfficeDev 26.8.0.0.alpha0 build `2c87e51e`. Poppler 26.09.0 extracted Item, Status and Notes columns and pending deleted text from each, as well as native PDF | Headless diagnostics only. A third-party save-back changed some ODT presentation and note semantics. |
| Output | A constrained table returned a layout error. All 20 wide text groups survived extraction. The macOS preview request reached native printing | No print job sent. See Sprint 081 for the subsequent cancellation checks. |
| Performance and access | The bundle stayed within budget. The browser probes covered RTL, large controls, focus and high contrast | No low-resource hardware qualification or native screen-reader pass. |

The full [visual suite matrix](COMPATIBILITY_TESTING.md) remains **not-run**. Keep compatibility claims bounded. Before a release, record the exact revision, hosted check results, open limits and artifact evidence in the release record. Never include machine-specific paths or private documents.

## Sprint 081 local acceptance — 28 December 2026

The [native acceptance record](sprints/sprint-081-native-acceptance.md) covers application and test revision `de78a2d4949d89e85320ff1bf2d79dc61fb8a34f`. The testing used generated documents. No hosted run, release tag or binary package is represented here.

| Environment | Observed | Remaining evidence |
| --- | --- | --- |
| macOS 27.3 arm64 | 413 Rust tests including the late print request regression. Native editing, both AppKit Quit paths, real Open and Save As cancellation and two visible print sheets passed. | Physical Dock click, OS session termination, positive native file selection and actual printer output. |
| Debian 12 arm64, WebKitGTK 2.50.6, GTK 3.24.38 | 412 Rust tests, native writing and two real Print dialog cancellations under D-Bus and Xvfb passed. The driver verified fresh frame text and an unchanged draft. | Desktop session with assistive technology and physical hardware. The isolated test omitted the system bus and real printers. |
| Windows x64 MSVC target | Rust 1.92 `cargo check --locked --workspace --all-targets --target x86_64-pc-windows-msvc --features tauri/custom-protocol` passed after including the existing artwork in an ICO resource. | Native WebView2, file dialogs, printing and input on a Windows host. |
| Frontend | 221 Vitest tests, Svelte checks, TypeScript lint and builds passed on Node 20.19.0, 22.12.0 and 24.20.0. The 601,431-byte distribution passed the size budget. Chromium and WebKit keyboard and composition diagnostics passed. | Native screen-reader announcements and physical input methods. Vite still warns about the 538,720-byte JavaScript chunk. |
| Office applications | Word 16.118.1 read the generated DOCX structure. LibreOfficeDev rendered, saved and reopened generated documents with [documented losses](COMPATIBILITY_TESTING.md#sprint-081-local-diagnostic). | Full interactive suite matrix, including Google Docs and ONLYOFFICE. |

### Constrained Linux diagnostic

One debug run of `native_workflow` used `WORD_MEASURE_IDLE=1` in a Debian container limited to one CPU, 1 GiB of memory and no swap. The ready interval ran from 1,307 to 3,310 ms. Median cgroup memory across 27 idle samples was 481.4 MiB. Peak memory was 537.0 MiB and the kernel recorded no out-of-memory events. These figures cover the entire container, including the virtual display and WebKit processes.

| Page load | Input to dirty state | Save | Reopen | PDF warning |
| ---: | ---: | ---: | ---: | ---: |
| 610 ms | 98 ms | 218 ms | 17 ms | 17 ms |

Timings include polling and temporary chooser responses. The sample is a small generated draft. A physical-device performance budget still requires representative documents, repeated runs and a specified device per [ADR 012](adr/012-platform-performance-budget.md).

## Sprint 082 cross-platform acceptance — 28 December 2026

The [Sprint 082 report](sprints/sprint-082-windows-acceptance.md) describes the checks and fixes. The integrated revision was `3890ce72ef6be42a2763368c002ac94d8b30adcb`. All document checks used generated samples.

| Environment | Result | Limits |
| --- | --- | --- |
| [Windows Server 2025 x64](https://github.com/900Labs/900Word/actions/runs/52278254506), WebView2 158.0.4370.61 | 396 Rust tests, generated editing, file protection and two visible print previews canceled with UI Automation. Both pages showed the expected text at print time and preserved the edited draft. | Hosted runner with synthetic shortcut. Physical Ctrl+P, older runtime fallback, Windows file pickers, visual layout and printer output remain open. |
| macOS 27.3 arm64 | 414 Rust tests and 223 frontend tests. The clean candidate gate, strict all-target Clippy, native editing, Quit, chooser cancellation and both print sheets passed. Cargo Deny passed, Cargo audit reported nine permitted warnings and npm reported zero vulnerabilities. | Vite warned about the 538,858-byte JavaScript chunk within the project size budget. OS session termination remains unqualified. |
| Debian 12 arm64, GTK 3.24.38 and WebKitGTK 2.50.6 | 413 Rust tests, 223 frontend tests, Svelte checks, TypeScript lint and a clean frontend build. Native editing, four chooser actions and repeat print cancellation passed on Xvfb. | GTK emitted a widget-realization warning during scripted Open. The isolated print run lacked a system bus. Both workflows completed with their content checks. |
| [Word 16.118.1 for Mac](COMPATIBILITY_TESTING.md#sprint-082-word-diagnostic) | Opened a generated DOCX, saved a distinct updated copy and checked its reimport and native ODT conversion. | Documented structural and layout changes. The interactive suite matrix is still open. |

The additional supervised macOS [native selection test](QUALITY_GATE.md) ran with the same frontend in a disposable app bundle. Save As and Open accepted the generated path. After discarding an intervening test edit the saved model matched and an independent decode confirmed bold text. CI runs only the cancellation case for those AppKit sheets.

### Accessibility and constrained Linux runs

On the same frontend at `458cc81715` the [AT-SPI check](ACCESSIBILITY.md#sprint-082-native-linux-checks) passed with AT-SPI 2.46.0. Mounted Chromium 151 and WebKit 26.5 checks used simulated IPC. Physical input methods and spoken output remain open.

Three debug workflow runs used one CPU, 1 GiB RAM and no swap. Median time to ready was 727 ms, median page load was 247 ms and the median of the three idle memory medians was 326.6 MiB. The highest peak was 446.3 MiB. No out-of-memory events occurred.

| Median input to dirty | Save | Reopen | PDF warning |
| ---: | ---: | ---: | ---: |
| 27 ms | 24 ms | 18 ms | 73 ms |

Memory includes the display server, D-Bus and WebKit processes. Timings include polling and substitute picker responses on a small generated document. These checks cannot establish performance on an older physical machine. Signing for Windows and macOS, hands-on Windows checks and physical older hardware are deferred.

## Sprint 083 document fidelity

On 28 December 2026 the [document fidelity changes](sprints/sprint-083-document-fidelity.md) were checked at `2abc751c2c8f8e36cc2fc5d30164aed5741ca506`. The [compatibility diagnostic](COMPATIBILITY_TESTING.md#sprint-083-docx-save-back) records exactly which generated files and application versions were exercised.

| Environment | Result |
| --- | --- |
| Clean macOS 27.3 arm64 clone, Rust 1.92.0, Node 22.22.3 | `npm run verify:release-candidate` passed 432 Rust tests and 223 frontend tests. The two opt-in external-copy tests were skipped by default and both passed separately. Strict workspace Clippy passed with all targets. |
| macOS, Rust 1.88.0 | `cargo +1.88.0 test --offline --locked -p word-docx -p word-odf -p word-fixtures -- --include-ignored` passed 192 tests with both generated external copies supplied. |
| Debian 12 arm64, Rust 1.94.0 | `cargo test --locked --offline -p word-docx -p word-odf -p word-fixtures` passed 190 tests without network access. The two external copies were omitted. |

The first macOS verification stopped when npm aborted at the build step. The standalone build and a complete rerun with four build jobs and four test threads passed. Vite retained its large-chunk warning. Cargo audit reported nine allowed warnings, Cargo deny passed and npm audit found zero vulnerabilities.

These are local source checks. They do not qualify a signed build, physical older hardware, Windows desktop behavior or a full office-suite compatibility matrix.

## Sprint 084 numbering, dates and images

On 28 December 2026 the [document changes](sprints/sprint-084-numbering-dates-images.md) landed locally in `3aa3f04e00e3d689cd9970966ef4d279ee856e69`. The editor follow-up at `e3c646275c5d831c49a9b50824135862469da0ef` changed only the editor, its test and its CSS. The Rust sources and lockfile were identical across these revisions.

| Environment | Result |
| --- | --- |
| Clean macOS 27.3 arm64 clone, Rust 1.92.0, Node 22.22.3 | `npm run verify:release-candidate` passed at both revisions. The final code passed 460 Rust tests, 230 frontend tests and `cargo clippy --locked --workspace --all-targets -- -D warnings`. Three opt-in test functions require external inputs. |
| macOS native shell | The [standard workflow](QUALITY_GATE.md#native-editing-workflow) at `e3c646275c` selected `dd/MM/yyyy`, added text and a footer field, saved and reopened the ODT, and returned `formattedFooterRestored` with the expected field and Settings token. |
| Mounted editor in Chromium 151 and WebKit 26.5 | Native list values displayed 1, 1, 2, 2, 1 across two parents, then 1, 1, 1, 2, 1 after indenting the third item. Also checked eight levels, adjacent lists, bullets, pasted markup, caret position and a narrow right-to-left container. |
| Rust 1.88.0 on macOS | The five packages below passed 326 tests with the opt-in environment variables set for both broad DOCX copies and Word’s illustrated copy. The separate Writer illustration check passed too. |
| Debian 12 arm64, Rust 1.94.0 | The portable tests below passed offline from an archive of `3aa3f04e00`. There were 323 passes and three external-input skips. |

```sh
cargo test --locked --offline -p word-core -p word-docx -p word-odf -p word-export -p word-fixtures
```

The [Word and Writer comparison](COMPATIBILITY_TESTING.md#sprint-084-visual-check) used generated documents only. The three opt-in functions passed for four saved files across the broad and illustrated samples. A separate local variation with a photographic JPEG and all four dates also survived both external saves. The three original DOCX and three ODT files matched regenerated inputs byte for byte.

The bundle stayed within budget with Vite’s existing large-chunk warning. Cargo audit reported nine allowed warnings, Cargo deny passed and npm audit found zero vulnerabilities. The portable and macOS results do not cover a Windows run, signing, a physical older computer or general office-suite compatibility.

## Sprint 085 multi-page reports

On 28 December 2026 we tested [the multi-page changes](sprints/sprint-085-multipage-writer.md) at local commit `5bc03cf60685fcdc4532fa414060999552635b26`. Only generated documents were used. The [application results](COMPATIBILITY_TESTING.md#sprint-085-multi-page-check) distinguish the headless Writer comparisons from the interactive Word check.

| Environment | Result |
| --- | --- |
| Clean macOS 27.3 arm64 clone, Rust 1.92.0, Node 22.22.3 | `npm run verify:release-candidate` passed with 490 Rust tests and 234 frontend tests. The six external-input tests were skipped by default and passed separately with the saved copies, including a second run for the other illustrated copy. Strict `cargo clippy --locked --workspace --all-targets -- -D warnings` passed. |
| macOS native shell | The [standard workflow](QUALITY_GATE.md#native-editing-workflow) returned `evenRegionsRestored` and `formattedFooterRestored` after setting the even header and live footer, toggling the option, applying, undoing, redoing, saving and reopening. |
| Chromium 151 and WebKit 26.5 | Mounted Settings checks covered the two independent switches and even-page fields at 760 × 560 with mocked file operations. The native run above used real ODT I/O. |
| Rust 1.88.0 on macOS | The five packages below passed 359 tests with `-- --include-ignored` and all six input variables set. The illustrated Writer check passed separately. |
| Debian 12 arm64, Rust 1.94.0 | The same packages passed 353 tests offline from an archive of `5bc03cf606` with six external-input skips. The container used a read-only source tree and no network. |

```sh
cargo test --locked --offline -p word-core -p word-docx -p word-odf -p word-export -p word-fixtures
```

The frontend measured 603,847 bytes within the performance budget. Vite still warned about a large chunk. Cargo audit reported nine allowed warnings, Cargo deny passed and npm audit found zero vulnerabilities. The three regenerated four-page originals matched the tested files byte for byte. Windows execution, signing, older physical hardware and physical printing were outside this run.

## Sprint 086 Writer and everyday editing

On 28 December 2026 we tested [the Writer and editing changes](sprints/sprint-086-writer-usability.md) at local source commit `a93db4fae66b5ca3fe8ed94de0752a4b5f4b87c2`. All document inputs were generated. No release was published.

| Check | Result |
| --- | --- |
| Clean macOS 27.3 arm64 clone, Rust 1.92.0, Node 22.22.3 | `npm run verify:release-candidate` passed 504 Rust tests and 254 frontend tests. The eight external-input tests skipped by default passed separately with saved copies. The additional illustrated Writer run passed. Strict `cargo clippy --locked --workspace --all-targets -- -D warnings` passed. |
| Writer 26.8 development build and Poppler 26.09.0 | All four inputs regenerated byte for byte. [The 24 comparisons](COMPATIBILITY_TESTING.md#sprint-086-writer-odt-check) matched. The two Writer ODT tests also passed on the second Writer save. Earlier generated Word for Mac DOCX copies were reused for regression checks. |
| Rust 1.88.0 on macOS | The five packages from the [previous run](#sprint-085-multi-page-reports) passed 375 tests with `-- --include-ignored` and all eight external inputs. |
| Native macOS | [Standard and minimum-size probes](QUALITY_GATE.md#native-editing-workflow) returned `everydayDraftRestored`, `formattedFooterRestored` and `evenRegionsRestored`. The 760 × 560 window exposed 760 × 528 in the WebView, with 445 px available on Start and 279 px on Home. AppKit Quit Save and Discard and both real chooser cancellations passed. |
| Debian 12 arm64, Rust 1.94.0, WebKitGTK 2.50.6 | The same five packages passed 367 tests offline with eight external skips. Both native workflows passed on the archived source in Xvfb. Start had 477 px and Home 271 px at a 760 × 560 inner size. The private session lacked AT-SPI and window decorations. |
| Chromium and WebKit with mocked file operations | Twelve configurations covered English, Arabic RTL and English with Large Toolbar and High Contrast at 760 × 560 and 1280 × 800. All 108 menu placements fit. Blank Home had 311 px at minimum, or 244 px with larger controls. Keyboard insertion and deletion of page breaks, Find, note cancellation and submission, table insertion, save and reopen passed. |

The desktop bundle was 627,452 bytes within budget. Vite still warned about a large chunk. Cargo audit reported nine allowed warnings, Cargo deny passed and npm audit found zero vulnerabilities. See the [interactive checklist](ACCESSIBILITY.md#everyday-editing-checks) for remaining physical input, speech and human usability checks. Windows runtime, signing, older hardware and physical printers were outside this run.

## Sprint 087 editing and review

We tested [editing, contents and history](sprints/sprint-087-editing-writer.md) at local source commit `4b733a45e0b3becf64e218051eb5064b81dcec33` on 28 December 2026. All documents were generated. No public release or signing was performed.

| Check | Result |
| --- | --- |
| Clean macOS 27.3 arm64 clone, Rust 1.92.0, Node 22.22.3 | `npm run verify:release-candidate` passed 519 Rust and 281 frontend tests. The ten external tests skipped by default passed separately. Strict all-target workspace Clippy passed. |
| Writer and Poppler | The inputs regenerated byte for byte. [Six ODTs](COMPATIBILITY_TESTING.md#sprint-087-contents-and-review) matched across 30 page comparisons with fresh profiles. All five external ODT model tests passed again after a second Writer save. |
| Rust 1.88.0 on macOS | Core, ODF, DOCX, export and fixtures passed 389 tests with external inputs enabled. We also reran the visual DOCX test on the Writer copy. Word inputs came from the earlier generated Mac Word checks. |
| Native macOS | Both [workflow runs](QUALITY_GATE.md#native-editing-workflow) returned `contentsDraftRestored`, `sessionHistoryRestored` and `trackedChangeReviewed`. The 760 × 560 window exposed 760 × 528 in the WebView, with 445 px on Start and 279 px on Home. AppKit Save and Discard on Quit and both native picker cancellations passed. |
| Debian 12 arm64, Rust 1.94.0, WebKitGTK 2.50.6 | The five packages passed 379 tests offline, with ten external skips. Both workflows passed under Xvfb on archived source. The 760 × 560 inner window retained 477 px on Start and 271 px on Home. No window manager or AT-SPI bus was available in this run. |
| Chromium and WebKit with generated data and mocked IPC | Both engines passed contents and history checks in English at 1280 × 800 and at 760 × 528 with large controls in Spanish and in high-contrast Arabic. The checks included invalid input, adding a removed row, tab order, history navigation and cancellation. |

Separate mounted checks during development reproduced and then verified the second-paragraph caret after Undo and Redo, typing after recording changes, revision decisions, clipboard identity, emoji deletion, contents navigation and synthetic composition. Native workflow probes also decoded the generated saved file independently in Rust. These checks do not establish physical input method behavior, screen-reader speech or usability with a representative group of people.

A follow-up check with 100 entries caught long history lists extending behind the buttons in taller windows. The corrected layout kept the last selected entry above the actions across 12 configurations. Chromium and WebKit each ran English, Spanish with large controls and high-contrast Arabic with large controls at both 1280 × 800 and 760 × 528. The native workflow now builds a long list through real edits and checks the oldest entry by keyboard.

The corrected desktop distribution measured 656,823 bytes. Vite warned about a chunk over 500 kB. Cargo audit reported nine allowed warnings, Cargo deny passed and npm audit found zero vulnerabilities. Windows testing, older physical hardware and signing on macOS and Windows remain deferred.

## Sprint 088 paste, drag and Writer Update Index

On 28 December 2026 we tested [Sprint 088](sprints/sprint-088-review-index.md) at local source commit `cb0b5e2011033b23c80c85236a34248914be371d`. All drafts were generated. No public release, signing or remote CI run was involved.

| Check | Observed result |
| --- | --- |
| Clean macOS 27.3 arm64 clone | `npm run verify:release-candidate` passed 535 Rust and 304 frontend tests. The 11 external cases passed separately. Strict all-target Clippy and the source scan passed. Cargo audit reported nine allowed warnings, Cargo deny passed, and npm audit reported zero vulnerabilities. The distribution was 674,058 bytes. Vite warned about the 603,260-byte JS asset. |
| Rust 1.88.0 on macOS | Core, ODF, DOCX, export and fixtures passed 405 tests including the external cases. A separate visual DOCX check also passed on the Writer copy. Prior Word saves were reused against byte-identical inputs. |
| Native macOS | Both sizes passed [all three transfer checks](QUALITY_GATE.md#native-editing-workflow), including the independently decoded ODT, review decisions and Undo. At 760 × 560 the workspace measured 445 px on Start and 279 px on blank Home. Quit handling and native Open and Save panel cancellation passed separately. |
| Debian 12 arm64, Rust 1.94.0, WebKitGTK 2.50.6 | The five portable packages passed 394 offline tests, with 11 external cases skipped. Both Xvfb native modes passed the transfer and disk checks on the archived commit. Minimum Start and Home workspaces measured 477 and 265 px. All 262 source hashes matched after execution. |
| Chromium 151 and WebKit 26.5 | Both ran the built app with generated data and simulated IPC. Thirty tasks covered paste discovery, selection, immediate typing, blocked transfers, Review and contents focus. Another 24 cases covered drag operations, including browser-generated pointer gestures, external text, selection changes and protected targets. File drops were canceled in the editor and shell. |
| Keyboard and accessibility | Twelve layout configurations covered contents and long history lists, including 760 × 528, Spanish large controls and Arabic high contrast. On Debian 12, WebKitGTK with simulated IPC and a real AT-SPI session exposed the modal and hid the editor until close. Orca 43.1 logged the prompt, text box, Cancel, restored editor line, Review and Accept. Tab reached Reject. Audio was routed to a silent device. |

### Writer evidence

The [six ordinary reports](COMPATIBILITY_TESTING.md#sprint-087-contents-and-review) regenerated byte for byte. Text and 144 dpi pixels matched on 30 page comparisons across two Writer saves and a native resave. The separate [Update Index runs](COMPATIBILITY_TESTING.md#sprint-088-writer-update-index) used two reports in each of two builds. Both titles survived. Writer replaced the manual entries. All four copies passed the Rust test for targets and review behavior. All 24 link activations reached the expected headings across both browser engines.

We rendered the four updated documents and their native ODT resaves with fresh macOS Writer profiles. All stayed on one page with the same words. On the Mac pair, the only changed pixels were in the index links, black after Writer refresh and dark blue after native save. Debian-produced copies also differed in spacing and line wrapping. No pixel-equivalence claim applies to explicit recalculation.

The native tests use generated clipboard and drag events. No participant study, listening test, physical input method, hands-on Windows check, signing or older physical machine was involved. Writer can drop private paragraph-review metadata. See [sharing guidance](PRIVACY.md#before-sharing-an-odt).
