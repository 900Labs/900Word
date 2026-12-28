# 900Word v0.2.0 audit

**28 December 2026** · [Source release](https://github.com/900Labs/900Word/releases/tag/v0.2.0) · [Audited commit 626b93941d](https://github.com/900Labs/900Word/tree/626b93941deb2ba4795eec15f5080bbf0e83eae7) · [Proposed Sprints 090–092](ROADMAP.md#proposed-sprints-090-to-092)

**Use v0.2.0 for local writing and testing on copies.** We built the release from source, created drafts, formatted text, navigated headings and reopened the tested ODT files. The main risks are silent changes to content, missed review decisions and overwriting newer work. Address those before widening distribution.

## What to do today

1. Use **File → Save As** and a new filename when exchanging documents or working on a file someone else could edit. Check the saved copy by reopening it. The absence of an import warning does not guarantee fidelity.
2. Keep the original open in its own editor for comparison. Check table headings and row counts, list markers and hidden text. A direct DOCX export and an export after saving and reopening ODT can differ.
3. While reviewing edits, avoid Replace, spelling replacements and editing inside an unresolved insertion. Resolve changes in 900Word. Check deleted text and custom contents labels before sharing.
4. Save regularly. **File → Autosave** takes a single temporary snapshot. It needs to be selected each time. Revision history is local to the open session.
5. Check addresses, image scale, page numbers and non-Latin text in the actual output. PDF, Print and HTML take different rendering paths.

## What we verified

| Area | Result and boundary |
| --- | --- |
| Release identity | The annotated tag, GitHub `main` **at audit start** and the archive’s embedded commit matched. The GitHub README matched the tagged file. All three downloads were present. Both hashes in [SHA256SUMS.txt](https://github.com/900Labs/900Word/releases/download/v0.2.0/SHA256SUMS.txt) passed. The uncompressed tar matched `git archive` with the [release builder’s settings](../scripts/build-source-release.sh). |
| Clean checkout | On Apple silicon with Rust 1.92.0 and Node 22.22.3, the [release gate](../scripts/verify-release-candidate.sh) passed 541 Rust, 310 frontend and four release tests. Formatting, strict workspace Clippy, public source checks and bundle budgets passed. The rebuilt inventory matched the published 459 Cargo and 128 npm records. |
| Office examples | The usual Rust run skips 11 tests that need external files. All 11 passed separately against saved generated copies. The extra Writer visual DOCX and second Writer Update Index pair passed. Freshly generated inputs matched earlier inputs byte for byte. Additional ODT cases below used LibreOfficeDev 26.8 Save As. No fresh Microsoft Word, ONLYOFFICE or Google Docs run. |
| Desktop | Repeated local macOS normal and minimum editing, Save and Discard on repeated Quit, real Open and Save As cancellations and two print preview cancellations with text checks. [Release CI](https://github.com/900Labs/900Word/actions/runs/52372187600) covered Intel macOS, Ubuntu and hosted Windows. Existing GTK dismissal and WebView2 shutdown diagnostics merit monitoring. No hands-on Windows or physical printing. |
| Usability | Chromium and WebKit opened Start, the editor, File, Insert and Settings at 1280 × 800 and at 760 × 560, including an Arabic minimum-size pass. The blank editor retained 311 px of height at minimum. Desktop commands were simulated in these checks. This is scripted evidence, without human assistive-technology or input-method acceptance. |
| Dependencies | npm audit found zero vulnerabilities. Cargo Deny passed and Cargo Audit reported seven allowed maintenance warnings. The hosted check found zero open code-scanning alerts and one medium Dependabot alert for the Linux glib test requirement. The [workspace overrides](../Cargo.toml) and [inventory check](../scripts/backports.mjs) select and verify the [patched glib and Tao copies](../vendor/README.md). Keep tracking the upstream versions. |
| Performance | The frontend totaled 677,639 bytes with a 606,841-byte largest asset. Both passed [the size limits](../scripts/check-bundle-size.sh). The performance smoke script times test processes. It cannot establish keystroke latency, idle memory or performance on an old computer. See [the history measurement](#history-memory). |

## Findings

The 19 findings below describe v0.2.0. **P1** means a credible risk to saved work, disclosure, review integrity or the ability to keep editing. **P2** means a reproducible fidelity or usability gap. **Deferred** items have a separate acceptance boundary. The sprint plan identifies which parts to fix first. The evidence comes from generated documents, focused probes and tagged source review. No application changes are included here.

### Protect originals and review decisions

| ID | Reproduction and impact | First acceptance check |
| --- | --- | --- |
| F-021 · P1 | Open an ODT twice. Save a newer edit in the second session, then save the first. The stale version wins. A generated two-copy test exercised the tagged [write path](https://github.com/900Labs/900Word/blob/v0.2.0/apps/desktop/src-tauri/src/lib.rs#L101-L130). Atomic replacement does not detect intervening edits. | Detect changed, replaced and missing destinations. Cancel or Save As must preserve the newer file and current draft, including during Quit. |
| F-022 · P1 | With a rejected save command, the [top Save button](https://github.com/900Labs/900Word/blob/v0.2.0/apps/desktop/src/App.svelte#L3298) left the previous status visible and raised an unhandled rejection in both browsers. The keyboard route reported the failure. | Use the same error handling from button, menu, shortcut and Quit. Announce failure, retain dirty state and keep the old bytes. |
| F-023 · P1 | In an unstyled ODT table, repeat a two-cell row three times and a nonempty cell twice in the next row. The [reader](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-odf/src/lib.rs#L3966-L3995) produced two rows and three cells instead of four rows and eight cells, with no warning. The resulting ODT is shorter. The [width warning](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-odf/src/lib.rs#L5400) depends on styled columns. Separately, a Writer invoice lost both heading cells inside `table-header-rows` with a warning. | Preserve supported repeats and header text. Warn and protect the source whenever expansion or representation is incomplete. Assert cell values, counts and original bytes. |
| F-024 · P1 | A DOCX paragraph containing visible text and a run marked Hidden with `w:vanish` imported both as ordinary text. No warning appeared. The wording stayed visible through ODT reopen and DOCX export. The [run parser](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-docx/src/lib.rs#L5185-L5319) skips the visibility property. | Distinguish true, false and absent flags. Exclude explicitly hidden content from ordinary output, explain the omission and test styled and mixed runs as separate cases. |
| F-025 · P1 | Turn on Record changes. Use Replace All on two occurrences of `old`. Both became `new` without a revision. Replacing a pending deletion also erased its review entry through ODT reopen. Same-session Undo recovered it. A spelling replacement likewise bypassed recording. See [replacement transactions](https://github.com/900Labs/900Word/blob/v0.2.0/apps/desktop/src/lib/editor.ts#L2914-L2964). | Track supported replacements or refuse before modifying content. Test pending deletions with recording on and off, one Undo, reopen, Accept and Reject. |

### Everyday editing and recovery

| ID | Evidence and consequence | Desired outcome |
| --- | --- | --- |
| F-026 · P2 | Selecting the pending insertion `abc` and typing `X` yielded `abcX`. A simulated Cut copied the insertion but left the source unchanged. See [editor input handling](https://github.com/900Labs/900Word/blob/v0.2.0/apps/desktop/src/lib/editor.ts#L1137). | Replace consistently or explain why the edit is blocked. Check the clipboard as well as both review outcomes. |
| F-027 · P1 | The [recovery command](https://github.com/900Labs/900Word/blob/v0.2.0/apps/desktop/src/App.svelte#L1050) is manual. [Temporary storage and retention](https://github.com/900Labs/900Word/blob/v0.2.0/apps/desktop/src-tauri/src/lib.rs#L2419-L2520) group snapshots by in-memory identity. Reopening one generated file produced different IDs. Three per group can consume the global 20. Discard deletes immediately. | Explain when a snapshot exists, confirm removal, preserve lineage across reopen and test restart and storage failures. Decide retention and consent before writing periodically. |
| F-028 · P2 | In Settings, type a header and change a margin. Apply Page kept the margin and cleared the pending header in both browsers. Both [Apply actions](https://github.com/900Labs/900Word/blob/v0.2.0/apps/desktop/src/App.svelte#L2720-L2758) reload both groups. | Apply either group first without losing the other input. Include validation failure, Undo and reopen. |
| F-029 · P1 | With one unchanged image, [history memory](#history-memory) grew by roughly one image per edit until the history limit. | Share unchanged asset bytes and prove that Undo, Redo and Restore retain the right images. |
| F-030 · P2 | [Direct paste](https://github.com/900Labs/900Word/blob/v0.2.0/apps/desktop/src/lib/editor.ts#L415-L435) into a blank document dropped bold and a link from two HTML paragraphs. A plain payload lost surrounding spaces and a blank paragraph. The plain-text preview preserved those characters. | Test both entry points with blank lines, formatting, links and Undo. Make fallback visible. |
| F-031 · P2 | Pasting a whole bookmarked heading duplicated its ID through ODT reopen. [Edit contents](https://github.com/900Labs/900Word/blob/v0.2.0/apps/desktop/src/lib/contentsEditing.ts#L31-L38) could no longer assign the original row to a unique heading. This used a synthetic whole-block clipboard selection. | Verify native copy versus move. Allocate fresh IDs to copies and keep the original contents destination stable. |

### Exchange and output

| ID | Evidence and consequence | Desired outcome |
| --- | --- | --- |
| F-032 · P1 | Direct DOCX export of two Writer ODTs changed numbered `L1` lists to bullets. [The exporter](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-docx/src/lib.rs#L7107-L7113) checks a literal ID. [Saving and reopening ODT first](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-fixtures/tests/writer_fidelity.rs#L150-L166) normalized it and masked the issue. Continued DOCX lists restarted across prose and mixed markers collapsed. Named ODT numbering also fell back to bullets. A Writer nested bullet tree survived parsing but fails the editable projection shape. | Use the list definition. Compare direct conversion with conversion after native reopen. Preserve simple markers and warn on other changed structures. |
| F-033 · P2 | Writer Save As collapsed leading spaces, five interior spaces and a tab in untracked text. A right-aligned Quote paragraph lost inherited margins in Writer. Native reopen retained the input. See [ODT whitespace](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-odf/src/lib.rs#L1545) and [automatic styles](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-odf/src/lib.rs#L965). | Compare significant characters and effective paragraph properties before and after a Writer save. |
| F-034 · P2 | [HTML and Print](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-export/src/lib.rs#L2351) emitted raw newlines and a tab. Both browsers displayed a three-line address as a single line. PDF and TXT retained the breaks. | Preserve soft breaks in body text, styled runs and cells. Inspect rendered text and a print-to-file sample. |
| F-035 · P2 | At 100%, a 1200 × 800 JPEG occupied 6.13 × 4.09 inches in an A4 PDF instead of a one-inch long edge. A PNG remained 1200 px wide inside a 720 px HTML container. Print CSS also let it overflow. See [PDF sizing](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-export/src/lib.rs#L2940) and [HTML figures](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-export/src/lib.rs#L1974). | Check portrait and landscape at 50%, 100% and 200%, with captions, image fallbacks and page bounds. |
| F-036 · P2 | A [TXT table](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-export/src/lib.rs#L1378) joined two cell paragraphs without a space. A two-column table produced three fields in its first row and one in the last after trimming. | Specify the cell paragraph separator and preserve every empty final cell. Assert the exact output. |

### Access, packaging and filesystem boundaries

- **F-037 · P2.** In both browsers, opening File exposed a menubar with no menu or menuitem roles. Stats and Document Inspector declared dialogs with no explicit focus target or close control. Tab skipped Stats. Browser behavior differed for the scrollable Inspector. Test a coherent disclosure or dialog pattern, Escape and focus return with assistive technology. [Current coverage](ACCESSIBILITY.md)
- **F-038 · Deferred until packaging.** The [package workflow](../.github/workflows/package-test.yml) and [scanner defaults](../scripts/scan-package-artifacts.mjs) point to a nested target folder. Cargo metadata selects the workspace target. The [configuration](../apps/desktop/src-tauri/tauri.conf.json) requests only the macOS app format. Resolve the real output root, choose a Windows format and fail if either expected bundle is absent. This is a configuration review. No package job or signing was performed.
- **F-039 · P2.** A generated macOS file lost a test extended attribute during [atomic replacement](https://github.com/900Labs/900Word/blob/v0.2.0/apps/desktop/src-tauri/src/lib.rs#L2562). Saving to a symlink replaced the link itself and left its destination unchanged. Document the link policy and verify metadata and permission failures per filesystem.

## History memory

The [model](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-core/src/lib.rs#L173-L184) clones a document to stage a command. Each [history entry](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-core/src/lib.rs#L1752-L1810) retains the prior document, including [owned image bytes](https://github.com/900Labs/900Word/blob/v0.2.0/crates/word-core/src/lib.rs#L1594-L1600).

| Committed edits | Text only | With one unchanged PNG |
| ---: | ---: | ---: |
| 0 | 2.5 MiB | 3.7 MiB |
| 25 | 3.0 MiB | 32.9 MiB |
| 100 | 4.1 MiB | 119.9 MiB |
| 130 | 4.2 MiB | 121.3 MiB |

Median peak resident memory of three fresh macOS arm64 processes per cell. The probe linked the debug `word-core` library. Start from `Document::new_untitled()`, optionally append an image block with a 768 × 512 RGB PNG of 1,180,583 bytes, then use `UndoStack::apply` to replace the first paragraph with one more letter per edit. Read `history_entries().count()` before exit and use `/usr/bin/time -l` per run. At 130 edits the count remained 100. These numbers measure the core probe alone. They exclude the desktop window and WebView.

## Remaining work beyond these sprints

- Keep binary delivery separate. Hands-on Windows use, older physical hardware, signing, notarization, runtime traffic observation and the [binary checklist](PUBLIC_RELEASE.md#binary-packages) remain open.
- The [PDF renderer](adr/006-pdf-export-strategy.md) uses limited text and image support. A multilingual sample produced ten substitutions. Print groups alternate page regions together and uses placeholder page fields. Confirm page counts before export and plan a separate rendering decision for multilingual fonts, accessible PDFs and repeating print regions.
- Help currently leads to About. Recent documents use generic session-only labels. Spanish coverage is partial and Arabic exercises RTL layout with English fallback. Validate discovery, screen readers and physical multilingual input with people before making accessibility claims.
- The desktop shell has over 7,000 lines. Extract shared save status, replacement rules and pending page settings as those paths change. Preserve integration tests across the editor, Rust model and serialized file.
- Review dependency PRs against the current lockfile before merging. Recheck upstream fixes for both local libraries and rerun native workflows before changing the desktop stack.

## Repeating the checks

Use a clean checkout of `v0.2.0` and the tools in the [release runbook](RELEASE.md). Run `npm ci`, `npm run verify:version -- --tag v0.2.0` and `npm run verify:release-candidate`. Repeat the [native workflows](QUALITY_GATE.md#native-editing-workflow) and [external document checks](COMPATIBILITY_TESTING.md) separately. Use generated files throughout.

The new cases above come from isolated audit probes. They still need committed regression tests. Use their inputs and acceptance checks when adding tests. For each file conversion, check the text, structure, diagnostics and original file separately. For each review operation, check Undo, both decisions and the reopened ODT. [Release verification](https://github.com/900Labs/900Word/actions/runs/52373998046)
