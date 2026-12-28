# Changelog

All notable changes to 900Word are tracked here.

## Unreleased

- Clarify setup and safe editing in the README. Add the [v0.2.0 audit](docs/AUDIT-v0.2.0.md), known limitations and [proposed Sprints 090–092](docs/ROADMAP.md#proposed-sprints-090-to-092). Application behavior is unchanged.

## 0.2.0 - 2026-12-28

### Release preparation

- Show the package version in About and correct the Spanish and Arabic labels. Verify the proposed version against the desktop app, workspace, lockfiles and release tag.
- Test the committed source archive and include checksums for both source and dependency inventory. Require the Rust audit tools on the release path.
- Document [Linux dependency fixes](docs/sprints/sprint-089-release-readiness.md#dependency-review) and [review precautions](docs/releases/v0.2.0.md#before-sharing).

### Security

- Include [glib and Tao source fixes](vendor/README.md) for string iteration and unavailable Linux displays. Verify the patched sources when generating the inventory.
- Omit ODT spans with explicitly hidden character styles and warn before saving a copy. Preserve intentionally blank first-page regions from v0.1.0.
- Ask before exporting pending paragraph revisions to DOCX. Explain possible deletion exposure in the same dialog.

- Validate recovery directories and reject symlinked or non-regular ODT and DOCX inputs. Reject oversized native output before replacing existing files or pruning recovery copies.
- Enforce bounded dimensions for supported direct and packaged images, including WebP. The shared JPEG reader handles legal marker padding.
- Keep hidden and conditional ODT sections out of visible content and warn before saving a reduced copy. Protect the original ODT when an import reports warnings.
- Updated the Rust and frontend dependency graphs, including ZIP, JSON, editor and build dependencies, while retaining Rust 1.88 support.
- Hardened ODT and DOCX package parsing against decompression-bomb denial of service. Expanded-size limits are now enforced against the real decompressed byte count on every archive entry read (not only the attacker-declared uncompressed size), in both preflight and content-read passes, so a small malicious package can no longer exhaust memory through a high-ratio or header-mismatched entry.
- Removed the redundant XML `DOCTYPE`/`entity` substring pre-scan in ODT and DOCX import that falsely rejected valid packages containing those words in comments or text. Real document-type declarations are still rejected via the XML parser event before content import.
- Added ODT embedded-image pixel-dimension validation. Imported PNG, JPEG, and GIF payloads that declare oversized dimensions are now rejected before the bytes are accepted, complementing the existing magic-byte and byte-size checks.
- Sanitized inline CSS in HTML and print-HTML export. Inline font family, text color, and highlight color are validated against a strict allowlist before emission, so document model values cannot inject CSS declarations into exported or printed HTML.
- Capped embedded images in HTML and print-HTML export with per-image and per-document limits and a figure fallback, mirroring the existing PDF export caps.
- Rejected non-ASCII link targets in PDF export URI annotations so corrupted links can no longer be emitted.
- Capped the undo/redo history to a bounded number of entries to prevent unbounded memory growth during long editing sessions.
- Bounded recursive block-walking in the document model with a depth guard so a deeply nested document cannot overflow the stack when computing statistics or resolving comments, notes, and tracked changes.
- Indexed spell-check suggestions by first character and length and capped candidate evaluation so a large user dictionary can no longer make spell checking quadratic per misspelled word.
- Closed a stat-to-read race in dictionary and personal-word loading by reading with a hard byte-counting cap instead of an unbounded read after the size precheck.
- Tightened the desktop content security policy with `form-action`, `base-uri`, `frame-ancestors`, and `object-src` directives.
- Sandboxed the WebView print iframe without script execution as defense in depth around the sanitized print HTML.
- Added an editor load-generation guard so a document-replacing action (undo, redo, open, recent, template, new) can no longer be silently overwritten by a stale editor-to-backend sync captured before the replacement.

### Editing and review

- Added [plain-text paste preview, recorded paragraph breaks and reviewed moves](docs/sprints/sprint-088-review-index.md). Reopen the ODT in 900Word to resolve pasted breaks. Other editors may remove review data.
- Recognize Writer’s recalculated links to verified headings and preserve valid date-only revision timestamps. Warn about custom entries in the contents editor.
- Keep narrow Review labels readable and the focused row visible in long dialogs. Block unsupported recorded transfers before they can silently edit the draft.

### Fixed

- Keep typing at the mapped caret after Undo, Redo and recording changes. Return to the editor after accepting or rejecting a revision. Follow contents links with the mouse or Enter.
- Group adjacent recorded typing and protect earlier changes and note references during recorded deletion. Backspace and Delete respect whole graphemes.
- Preserve supported picture placement, image descriptions, caption attachment, unequal column widths and simple footnotes and endnotes through Writer ODT Save As. Keep line breaks around links, paragraph spacing, and supported bold, color and highlighting. See [the Writer checks](docs/COMPATIBILITY_TESTING.md#sprint-086-writer-odt-check).
- Start typing immediately in a blank document. Split and join paragraphs, insert line breaks and move through table cells by keyboard. Keep the editor visible at 760 × 560 and keep Find available from every editor tab.
- Show a picture at the same long-edge scale as its exported file. Fit menus to the window in both layout directions and return focus after dismissing Find or a note dialog.
- Set separate even-page headers and footers, including intentional blanks. PDF ranges keep the original page numbers and sides. Disabled text stays in native ODT files.
- Keep hard page breaks, custom paper size, margins, simple numbered lists and supported dates after LibreOffice Writer saves an ODT. See [the four-page checks](docs/COMPATIBILITY_TESTING.md#sprint-085-multi-page-check).
- Show nested numbers in Word, restart child numbering under each parent and preserve separate lists. Keep supported numeric dates live through DOCX and ODT conversion. Choose a format when inserting a header or footer date.
- Preserve landscape and portrait proportions in DOCX and ODT and align side captions with their pictures. See [the illustrated and photographic checks](docs/COMPATIBILITY_TESTING.md#sprint-084-visual-check).
- Keep supported page fields live and reconnect generated contents links, image captions and alignment after Word or Writer rewrites the DOCX. Preserve explicit column proportions on export. See the [tested examples and limits](docs/COMPATIBILITY_TESTING.md#sprint-083-docx-save-back).
- Preserve long generated contents lists when reopening a native ODT. Keep edited and excess DOCX rows visible without adding a second title.
- Ignore Word’s empty comment reference marker when reading an otherwise supported comment.
- Keep ordinary text after an ODT insertion or deletion outside the closed revision when reopening the document.
- A blank document now opens when Rust omits default style properties. Formatting and review controls follow the current document.
- New, Open, Recent, templates, recovery, window close and application Quit now check pending edits and offer Save, Discard or Cancel. A recovery-list warning no longer masks a successful save.
- Apply multi-command editor actions as one undo step. Moved comments and notes retain their bodies through a paragraph split and ODT reopen.
- Find and spelling corrections use the original ranges, including empty paragraphs and Unicode case expansion. Selection and document word estimates share the same counting policy.
- Remove unsupported XML control characters from edited content. Preserve numeric references in supported ODT and DOCX text, plus the five predefined ODT XML entities.
- Preserve visible ODT section text, distinct supported range comments, column declarations, captions and page regions. Report unsupported point annotations.
- Keep supported DOCX content-control text, wrapped cells, headers, blank paragraphs and repeated image occurrences with distinct drawing identifiers.
- Prevent pagination retries without progress and wrap text using font widths. Report unsupported WinAnsi characters for the selected PDF pages. Warn about pending deletions before export and print.
- Protect unsaved edits on ordinary macOS AppKit quit requests, including the path used by Dock Quit. A failed or canceled save keeps the draft open.
- Release the macOS print preview after dismissal and isolate repeated Linux and Windows print requests in fresh frames.
- Keep provisional input candidates out of tracked text edits. Preserve input method keystrokes, restore focus after menu dismissal and support keyboard navigation of ribbon tabs in both text directions.
- Supply the Windows resource compiler with an ICO containing the existing application artwork.
- Route Windows Ctrl+P through the document print action so WebView2 can display the generated document without the editing interface.
- Restore the caret after dismissing a draft decision and handle Shift+Tab when WebKitGTK reports an unidentified key.
- Editor undo/redo, open, open-recent, and template-load actions no longer race with in-flight editor syncs, which previously could silently re-apply edits the user had undone.

## 0.1.0 - 2026-07-07

### Release Prep

- Defined `v0.1.0` as a public source release for developers and early testers, not a signed binary installer release.
- Froze public claims around local ODT editing, bounded DOCX import/export conversion, current export/print paths, and no telemetry by default.
- Documented conservative known limitations for open-source users, including deferred binary distribution, broad office-suite compatibility, cloud/collaboration, plugin runtime, deterministic pagination, and full Word/LibreOffice parity.
- Added release-candidate verification for version consistency, clean source status, Git connectivity/integrity, public source privacy scanning, and full local validation before tagging.
- Added dedicated `v0.1.0` release notes and a public-safe release evidence flow that keeps validation instructions in source while recording concrete commit, tag, CI, archive checksum, and SBOM evidence in GitHub release notes or a later evidence update after those values exist.

### Added

- Edit a table of contents on Insert, preview a refresh from headings and remove the table without removing its heading bookmarks.
- Browse and restore up to 100 earlier edits in Review → Revision history. History stays in the current document session. Restoring is undoable.
- Exchange [supported contents and text revisions](docs/FILE_FORMATS.md#contents-and-review-in-writer) through Writer ODT. Verify the generated Creek Crossing report after Writer Save As.
- Insert and remove explicit page breaks in the editor. Add a footnote or endnote from Insert, then edit its text in Review → Notes. See [Sprint 086](docs/sprints/sprint-086-writer-usability.md).
- Repository bootstrap with Rust workspace, Tauri/Svelte desktop shell, public documentation, validation scripts, and governance scaffolding.
- Initial `word-core`, `word-odf`, `word-spell`, `word-export`, and `word-fixtures` crates.
- TXT, sanitized HTML, basic PDF export-to-path workflows, and sanitized WebView print preparation.
- Release hardening scripts for bundle budgets, package artifact scans, runtime offline source/capability checks, SBOM generation, and performance smoke.
- Version consistency checks across package manifests, package-lock release entries, Tauri config, Cargo workspace package metadata, and the visible About/version string.
- Public-release privacy scanning for source files.
- Heading navigator sidebar and safe hyperlink insert/edit/remove workflows.
- Editable table projection for supported table cells and a default 2x2 insert-table command.
- Section-level header/footer MVP with simple page fields for page number, total page count, and date.
- Local image insertion MVP for PNG, JPEG, GIF, and WebP files with embedded document assets, ODT round-trip support, and offline HTML data-URL export.
- Image polish MVP with editable alt text, captions, alignment, and scale metadata preserved through `word-core`, ProseMirror text sync, ODT save/reopen, and sanitized HTML/print HTML export.
- Bookmarks and internal links MVP with safe generated block IDs on paragraphs/headings, compact editor controls, ODT `text:bookmark` round-trip, and sanitized HTML element IDs/fragment hrefs.
- Table structure editing MVP with bounded row/column insert sizes and contextual add/delete row, add/delete column, and delete-table controls for editable tables.
- Image resize UX with a direct selected-image drag handle that updates durable bounded scale metadata, plus generic oversized-image import guidance that avoids path and filename disclosure.
- Expanded generated starter template gallery for formal letters, school reports, project reports, resumes, meeting minutes, memos, invoice-style documents, and flyers using only placeholder-safe document model blocks.
- Creation workspace polish with richer deterministic CSS-only template previews, a compact page setup summary on the Start Center, and visible page-size and margin preset controls in Settings without changing file formats, the backend document model, network behavior, telemetry, cloud sync, or plugin runtime scope.
- User Template Library MVP with private app-data ODT storage, opaque user-template IDs, sanitized display names, generated-template protection, local create/delete/load controls, and privacy-safe summaries/errors.
- Editor viewport controls for Draft/Page Layout, Fit Width/100%/custom zoom, and simple show/hide rulers without adding document metadata or deterministic pagination claims.
- Keyboard shortcut polish with tested command normalization, guarded form-field behavior, visible shortcut hints, replace focus, Cmd/Ctrl+Y redo, and PDF export shortcut routing through the existing export path flow.
- Comments MVP with bounded local comment threads, privacy-safe `Local User` author defaulting, inline text anchors, a compact comments sidebar, resolve/reopen/delete controls, visible editor markers, and 900Word-authored ODT annotation round-trip support.
- Track Changes MVP with local Record changes state, visible text insertion/deletion marks, individual and bulk accept/reject controls, privacy-safe `Local User` authorship, timestamps, and 900Word-authored ODT round-trip support through `word900` metadata.
- Table of Contents MVP with a durable generated `word-core` block, H1-H3 heading-derived entries, safe generated bookmark targets, a local insert/update menu command, editor rendering as a linked contents block, and 900Word-authored ODT preservation through `word900` metadata without page-number fidelity claims.
- Footnotes/Endnotes MVP with bounded local note metadata, inline ProseMirror note-reference atoms, compact desktop insert controls, a Notes sidebar for stored note bodies, 900Word-authored ODT `text:note` round-trip, unsupported-note fallback warnings, and conservative TXT/HTML/print HTML/basic PDF note body export without page-bottom layout claims.
- Autocorrect and Smart Typing MVP with local disabled-by-default settings for sentence capitalization, smart quotes, double-hyphen em dashes, allowlisted typo replacements, and simple `- ` / `1. ` list triggers that apply only to user typing in the editor.
- Expanded Stats Panel MVP with a compact bottom-toolbar document information panel for word/character/paragraph counts, estimated pages, estimated reading time, selection words, comments, track changes, images/assets, footnotes/endnotes, and page size without adding document metadata or pagination fidelity claims.
- Accessibility and Low-Resource Mode MVP with disabled-by-default local settings for larger toolbar controls, reduced motion, and low-resource UI simplification without adding document metadata, export changes, telemetry, network access, cloud sync, accounts, or new dependencies.
- Recovery Snapshots MVP with versioned opaque recovery tokens, owner-only local recovery writes on Unix, dirty unsaved recovery opens, validated discard scope, and bounded retention of 3 snapshots per document and 20 snapshots overall.
- Document Inspector MVP with File menu and bottom-toolbar access to local aggregate format, save-state, created/modified metadata timestamps, page, core stats, embedded image bytes, comments, tracked changes, notes, and privacy warnings while keeping local paths and filenames backend-only.
- DOCX compatibility MVP with conversion-only `.docx` open/export, bounded WordprocessingML ZIP/XML validation, simple paragraph/heading/inline mark/hyperlink/list/table conversion, generic warnings for degraded imports, and minimal valid DOCX export without changing ODT as the canonical saved format.
- PDF pagination/export settings MVP with typed export options, deterministic lightweight text pagination, one PDF page object per generated page, simple repeated header/footer text with page fields, explicit page-break handling, PDF page-range export, and privacy-safe range validation errors.
- DOCX page-region compatibility for simple default and first-page headers/footers plus page-number, page-count, and date fields through the existing `word-core` `PageRegions` model, while keeping DOCX conversion-only and ODT canonical.
- DOCX image/media conversion MVP for safe embedded PNG, JPEG, GIF, and WebP image relationships through existing `word-core` assets and `ImageBlock`s, with generic warnings for unsupported or unsafe media and no linked/remote image fetching.
- DOCX comments conversion MVP for simple anchored comments through existing `word-core` comment threads and inline anchors, with generic warnings for unsupported or unsafe comment parts and no threaded/reply or resolved-state DOCX fidelity claims.
- DOCX tracked changes conversion MVP for simple text-only `w:ins` and `w:del` revisions through existing `word-core` inline tracked changes, generated safe local change IDs, privacy-safe author/date handling, generic fallback warnings for unsupported review markup, and simple 900Word-authored revision export without full Word review fidelity claims.
- DOCX footnotes/endnotes conversion MVP for simple relationship-resolved `word/footnotes.xml` and `word/endnotes.xml` parts through existing `word-core` notes, generated safe local note IDs, generic fallback warnings for unsupported notes, and generated 900Word-authored DOCX note parts without page-bottom placement, continuation separator, cross-reference, or full Word note fidelity claims.
- PDF table and image placeholder rendering MVP with lightweight vector table cell boxes, wrapped cell text, and aligned/scaled figure placeholder boxes for image alt/caption metadata without raster embedding or asset metadata emission.
- PDF link annotation MVP with bounded active URI annotations for safe external `http`, `https`, and `mailto` text links in generated PDFs, while keeping exact glyph-level geometry deferred.
- PDF internal destination MVP with bounded `/Dest` link annotations for safe internal `#bookmark` links and generated TOC entries when the target bookmark exists on exported PDF pages, with unsafe, missing, duplicate, out-of-range, or over-budget targets falling back to visible text only.
- PDF note backlink MVP with bounded `/Dest` link annotations between exported footnote/endnote reference labels and appended note-body rows when both sides exist in the selected PDF pages, without page-bottom note layout or note-continuation fidelity claims.
- PDF JPEG image embedding MVP with bounded safe in-document baseline JPEG image XObjects, APP/COM metadata marker stripping, visible placeholder fallback for unsupported or over-limit image payloads, preserved alt/caption text, page-range-aware image resources, and no new heavy image-processing dependency.
- Dictionary Manager MVP under Settings with offline/local-only status, existing local dictionary refresh, active dictionary selection through the current settings flow, installed bundled/user dictionary metadata, and privacy-safe source labels without downloads, cloud sync, telemetry, or plugin runtime behavior.
- Persistent local settings MVP with sanitized app-data storage, forced-disabled telemetry on save/load, private atomic writes where supported, safe malformed-file fallback to defaults, and no document paths, filenames, usernames, hostnames, account/cloud identity, telemetry IDs, network state, document text, or recent paths stored.
- Local settings reset MVP with a Settings button and backend command that rewrites sanitized defaults through the existing private atomic settings path, returns telemetry-disabled defaults to the UI, and keeps errors free of path or identity details.
- Personal Dictionary Manager MVP under Settings with local normalized word listing, per-word removal, generic unavailable states, privacy-safe IPC errors, and owner-only personal dictionary rewrites where supported.
- Local Hunspell dictionary install MVP under Settings with native `.aff`/`.dic` selection, normalized app-data copies, generic selected-state labels, privacy-safe install errors, and no downloads, remote lookup, cloud sync, telemetry, plugin dictionaries, or document metadata changes.
- Local user dictionary removal MVP under Settings with user-only remove actions, bundled dictionary protection, app-data-only Hunspell pair deletion, personal word preservation, active dictionary fallback, generic errors, and no paths, filenames, network behavior, telemetry, plugin dictionaries, or document metadata changes.
- Table Cell Styling MVP with durable bounded cell background, per-cell text alignment, and border visible/hidden metadata in `word-core`, compact contextual editor controls, 900Word-authored ODT `word900` preservation, and sanitized HTML/print/PDF projection without table layout engine, merged cells, formulas, network behavior, telemetry, accounts, or cloud sync.
- Plain-Text Tabular Paste MVP that turns bounded simple TSV clipboard text into supported editable ProseMirror tables, pads one-cell-short rows with editable empty cells, and falls back to existing paragraph/list paste for out-of-bounds or irregular input without adding spreadsheet parsing, telemetry, network behavior, accounts, or cloud sync.
- JPEG Import Metadata Stripping MVP that removes APP0-APP15 and COM marker payloads from accepted local JPEG/JPG imports before embedding document assets, without decoding, recompressing, resizing, downsampling, adding heavy image dependencies, or changing PNG/GIF/WebP import behavior.
- Table Column Widths MVP with durable bounded per-mille column width hints for rectangular editable tables, compact contextual width controls, 900Word-authored ODT `word900` preservation, sanitized HTML/print colgroups, and proportional lightweight PDF table projection without adding a full layout engine or arbitrary CSS.
- DOCX table width interoperability for bounded editable tables, importing simple `w:tblGrid` hints into sanitized per-mille `word-core` widths and exporting 900Word-authored widths as minimal generated DOCX grid hints while keeping ODT canonical and DOCX conversion-only.
- DOCX table-of-contents interoperability for 900Word-authored generated TOCs, exporting visible styled TOC rows with safe internal bookmark links when targets are unique, importing the generated style/link shape back into `word-core`, and preserving safe paragraph/heading bookmark targets through minimal DOCX bookmark markers without claiming Word TOC field-code or page-number fidelity.
- DOCX table cell presentation interoperability for the existing bounded 900Word cell styling subset, importing/exporting safe light cell fills, all-borders-hidden markers, and simple cell text alignment while ignoring arbitrary colors, partial borders, rich table themes, and full table layout fidelity.
- DOCX paragraph formatting interoperability for the existing bounded 900Word paragraph format subset, importing/exporting simple alignment, automatic line spacing, spacing before/after, start/end indents, and first-line or hanging indents while ignoring unsupported line rules and out-of-bounds values.
- DOCX inline formatting interoperability for the existing bounded 900Word inline text subset, importing/exporting strikethrough, superscript, subscript, supported menu font sizes, safe direct text colors, and the safe highlight palette while ignoring Word font-family inheritance, theme colors, arbitrary highlights, and broad run-style fidelity.
- DOCX page setup interoperability for the existing bounded 900Word page setup model, importing/exporting simple section page width, height, and margins while keeping multi-section layout, orientation semantics, columns, header/footer distances, and deterministic pagination deferred.
- DOCX explicit page-break interoperability, importing/exporting top-level body paragraph `w:br w:type="page"` as local `PageBreak` blocks while keeping tracked-change page breaks, table-cell page breaks, layout-generated page markers, column-break semantics, and deterministic pagination deferred.
- DOCX paragraph page-break-before interoperability, importing supported top-level body paragraph `w:pageBreakBefore` flags as local `PageBreak` blocks while keeping nested paragraph flags, full pagination semantics, and hidden Word layout fidelity deferred.
- DOCX generic font-family interoperability, importing/exporting allowlisted Word run fonts as bounded 900Word generic families while ignoring arbitrary font names, theme fonts, embedded fonts, and exact font fidelity.
- DOCX run shading interoperability, importing safe direct `w:shd` run fills as the existing 900Word highlight palette while ignoring pattern fills, theme fills, arbitrary colors, and broader Word run-style fidelity.
- DOCX image scale interoperability, importing/exporting bounded generated square `wp:extent` values as existing 900Word image scale metadata while keeping arbitrary sizing, cropping, compression, and full media layout fidelity deferred.
- DOCX generated image caption interoperability, exporting 900Word image captions with a generated `Word900ImageCaption` style and importing that style back only when it immediately follows a supported image block.
- DOCX image alignment interoperability, importing/exporting simple left/center/right paragraph alignment around single supported images as existing 900Word image alignment metadata while keeping floating, wrapping, anchoring, and full media layout fidelity deferred.
- DOCX image alt-text interoperability, importing supported drawing `descr`/`title` metadata into existing 900Word image alt text and exporting local alt text on generated drawing metadata without preserving source image names or paths.
- External office-suite compatibility testing matrix and release evidence policy for Microsoft Word, Google Docs, LibreOffice, and ONLYOFFICE claims using generated or sanitized placeholder documents only.
- Generated compatibility fixture artifact helper for producing local ignored ODT, DOCX, TXT, HTML, print HTML, and PDF placeholder samples from `word-fixtures` for manual suite testing without private documents.
- Export and print UX polish with scannable TXT, sanitized offline HTML, lightweight PDF snapshot, and bounded DOCX conversion choices, shared tested PDF page-range validation, and clearer sanitized WebView/browser print labeling without changing export backends or file-format behavior.

### Fixed

- Editor toolbar selection handling now preserves selected text/current blocks for core inline mark and paragraph/heading buttons during mouse or pointer activation.
- HTML and print HTML image figure export no longer emits a duplicate quote after generated `style` attributes.
