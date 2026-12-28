# Architecture

900Word is a local-first desktop application with a Rust-owned document core and a web-based editor projection.

## System Shape

```text
Svelte 5 UI + ProseMirror
        |
        | typed Tauri IPC
        v
Tauri commands in apps/desktop/src-tauri
        |
        v
Rust workspace crates
  - word-core: canonical document model
  - word-docx: DOCX import/export conversion
  - word-odf: ODT package read/write and validation
  - word-spell: dictionary boundary
  - word-export: TXT, HTML, PDF export
  - word-fixtures: sanitized generated fixtures
```

## Source Of Truth

`word-core` owns durable document truth. ProseMirror is an editing projection, and ODT is the persisted package format. DOCX is a conversion format. Importing a `.docx` file or recovering a snapshot opens an unsaved document with no active path. Save opens the Save As chooser to establish an `.odt` path when necessary. Exporting a `.docx` file leaves the active path and dirty flag unchanged.

The editor schema accepts only nodes and marks with matching `word-core` semantics. Sprint 009 adds editable ordered/unordered list nodes, paragraph direct-format attributes, and inline text-style attributes on top of the original paragraph, heading, text, and inline mark projection. Sprint 010 adds selection-derived toolbar state, list-aware Enter/paste behavior, and a durable update-style-from-selection command for selected paragraph style properties. Sprint 011 adds a live Heading 1/2/3 navigator derived from projected `word-core` blocks and exposes insert/edit/remove hyperlink UI for the existing safe link mark. Sprint 012 adds an editable table projection for table cells containing paragraphs, headings, or lists. Sprint 017 extends that projection with bounded insert-table sizes plus row/column add/delete and delete-table controls for editable rectangular tables. Sprint 013 adds section-level header/footer page regions and typed page fields in `word-core`, while the desktop editor keeps them in Settings as a simple text-backed surface rather than projecting them into the ProseMirror body editor. Sprint 014 adds a non-editable ProseMirror image atom that round-trips to `ImageBlock` and displays only embedded `AssetRef` bytes as offline data URLs. Broader ProseMirror nodes remain unavailable until `word-core` has matching durable semantics and import/export tests. Documents that contain unsupported nested table-cell content or other modeled-but-unprojected blocks open in a read-only editor projection with warnings until those blocks have complete projection support.

Import flow:

1. Rust validates and parses the input file.
2. Rust converts supported content into `word-core`.
3. Rust emits warnings for unsupported content.
4. The frontend receives sanitized editor JSON, never raw imported HTML.

Editor sync flow:

1. ProseMirror emits a constrained editor JSON document.
2. The frontend converts supported editor nodes back into `word-core` blocks.
3. The frontend sends an ordered `apply_document_commands` batch for one projected transaction. Single native actions can still use `apply_document_command`.
4. `word-core` validates the batch on a staged document, prunes references on the final state and records a single undo entry for a real change.
5. The frontend adopts the returned document. Absent style properties mean defaults. Reactive state drives both editor permissions and toolbar summaries.
6. Save, snapshot, replacement and sharing drain pending DOM and editor commands. The [draft workflow](../apps/desktop/src/lib/draftWorkflow.ts) serializes document transitions and offers Save, Discard or Cancel for dirty work.
7. `word-odf` enforces the native package budget before the desktop writes saved files, templates or recovery snapshots. After Save, the result records the new target and reports a recovery-list problem independently.

On macOS, the [termination plugin](../apps/desktop/src-tauri/src/macos_termination.rs) adds the optional `applicationShouldTerminate:` method to the locked Tao application delegate. It refuses to overwrite an existing implementation or install on a different class. The plugin derives the selector signature from the objc2 AppKit bindings and verifies it after registration. This keeps Quit protection active when the running system lacks optional protocol metadata. The initial AppKit request is canceled while the editor drains input and decides whether to approve an ordinary Tauri exit. The OS may need a second logout or restart request. Check this integration before updating Tao or Tauri.

For printing, Rust generates a sanitized document. The [macOS preview](../apps/desktop/src-tauri/src/printing.rs) serves it once to a dedicated local WebView. An AppKit completion callback disposes of that specific window after cancellation or completion. Other hosts use a [fresh sandboxed frame](../apps/desktop/src/lib/printWorkflow.ts) after load and font readiness. See [ADR 006](adr/006-pdf-export-strategy.md).

DOCX conversion flow:

1. The desktop UI accepts `.docx` through the Open dialog or the explicit DOCX export option.
2. Rust validates extension, traversal, ZIP package shape, entry sizes, XML depth, unsafe paths, symlink/encrypted entries, macro/executable-like entries, and entity declarations.
3. `word-docx` converts the supported subset through `word-core` and emits generic warnings for degraded or ignored import content.
4. DOCX export writes a minimal package from `word-core`; it is not used for native save/reopen state.

Image insertion flow:

1. The desktop UI opens a native file dialog filtered to PNG, JPEG, GIF, and WebP.
2. The selected path is passed directly to Rust IPC and is not stored in frontend state.
3. Rust validates traversal, extension, file kind, byte size, and image magic bytes.
4. Rust copies bytes into `document.assets` under a generated `image-<uuid>.<ext>` asset id.
5. Rust inserts an `ImageBlock` at the requested top-level position or appends safely.
6. The frontend receives the updated document model with embedded asset bytes, not a source path or private source filename.

## ODT Boundary

`word-odf` owns OpenDocument Text package validation and conversion for the current MVP subset. It does not expose raw imported XML or HTML to the frontend.

Current ODT support covers:

- Paragraphs and headings with `word-core` style IDs.
- Paragraph style registry properties for 900Word-authored paragraph style updates.
- Paragraph direct formatting for 900Word-authored alignment, line spacing, spacing, and indents.
- Inline text runs with bold, italic, underline, strikethrough, superscript, subscript, font family, font size, text color, highlight color, and safe `http`, `https`, or `mailto` links.
- Ordered and unordered lists with 900Word-authored list item levels.
- Tables with paragraph content inside cells.
- Page breaks as explicit `word-core` blocks.
- 900Word-authored headers, footers, independent first-page and even-page header/footer regions, and page-number/page-count/date fields.
- Metadata title read/write.
- Embedded PNG, JPEG, GIF, and WebP payloads through `AssetRef` bytes and `ImageBlock` references.

Package preflight enforces raw package size, entry count, entry size, expanded size, path depth, XML depth, image size, safe archive paths, symlink rejection, encrypted entry rejection, executable/script entry rejection, first-entry stored ODT mimetype validation, image magic-byte validation, and XML entity/doctype rejection. Unsupported ODT elements are imported with warnings. Unsafe text links are stripped with warnings. Remote or path-traversing image references are ignored with warnings. Unsupported external header/footer complexity imports with warnings and read-only page-region state so save operations refuse to silently flatten it.

## Editing and Writer ODT conversion

The [editor](../apps/desktop/src/lib/editor.ts) splits and joins compatible text blocks, steps through cells and represents a top-level hard break as one atomic node. A transaction goes through the same [projection](../apps/desktop/src/lib/documentProjection.ts) and native undo path as other edits. The [note dialog](../apps/desktop/src/lib/NoteDialog.svelte) returns text or cancellation. Insertion batches the reference and note body. Updating a note changes the stored body while the existing reference stays in place.

On a same-draft rebuild, [selection mapping](../apps/desktop/src/lib/editSelection.ts) maps positions across content changes. It ignores presentation-only differences. A replacement opens a fresh selection. The busy guard waits for the editor to become interactive before returning focus.

The [contents dialog](../apps/desktop/src/lib/ContentsDialog.svelte) submits heading block indexes. [Core](../crates/word-core/src/lib.rs) validates targets and stores stable bookmarks. [History](../apps/desktop/src/lib/HistoryDialog.svelte) sends a retained token to [the desktop session](../apps/desktop/src-tauri/src/lib.rs). Restore copies the chosen document into the current session, pushes the displaced draft onto Undo, clears Redo and leaves file state protection intact. Replaced and evicted entries expire.

The [ODT reader](../crates/word-odf/src/lib.rs) resolves [basic character styles](../crates/word-odf/src/text_styles.rs), [figure styles](../crates/word-odf/src/image_styles.rs) and [column declarations](../crates/word-odf/src/table_widths.rs) against preflighted XML. Frame extents must agree with the embedded asset. Repeated column declarations expand only within the model bounds. Source note identifiers are checked independently of local identifiers. [Real-copy tests](../crates/word-fixtures/tests/writer_fidelity.rs) compare bytes, presentation, cell content and reference positions through native reopen and conversion.

## Page selection and interoperability

[Sprint 085](sprints/sprint-085-multipage-writer.md) keeps six paragraph collections and two switches in `PageRegions`. The [Settings projection](../apps/desktop/src/lib/documentProjection.ts) submits one undoable command batch, reusing unchanged blocks. A protected region locks the whole form, even when its controls are hidden. The editor uses the first section.

The ODT reader associates the first master page with [its named layout](../crates/word-odf/src/page_layout.rs). Standard left and first regions carry active overrides. Private elements keep inactive text for the next native edit. The DOCX reader treats section references and display settings separately. The PDF exporter calls `PageRegions::for_page_in_section` with the original page number after pagination. See [the four-page test](../crates/word-fixtures/tests/multipage_fidelity.rs) for the assertions across both codecs.

## DOCX Boundary

`word-docx` owns bounded WordprocessingML package conversion. It covers paragraphs, Heading 1-3 paragraph styles, bold/italic/underline runs, safe `http`, `https`, `mailto`, and safe internal-fragment hyperlinks, contiguous simple lists, simple tables, simple regular, first-page and even-page headers and footers with page-number/page-count/date fields, safe embedded PNG/JPEG/GIF/WebP image media, simple anchored comments, [text-only insertions and deletions](sprints/sprint-039-docx-tracked-changes.md), and [simple footnotes and endnotes](sprints/sprint-040-docx-notes.md).

[Sprint 084](sprints/sprint-084-numbering-dates-images.md) keeps the flat sequence of `ListItem.level` values in the model. The editor assigns native `li[value]` markers with ProseMirror decorations so the numbers update without altering editable text. The ODT writer builds nested lists and the DOCX writer assigns each list a numbering instance. HTML builds nested elements while TXT and PDF count siblings at each depth. `PageField` owns the date patterns and UTC display formatting. The editor’s date tokens preserve the distinction between an explicit ISO format and the default. Both package writers use `scaled_image_extents_emu` for proportional raster dimensions.

The [round-trip tests](../crates/word-fixtures/tests/docx_fidelity.rs) take generated DOCX through native ODT, a new DOCX and reimport. They compare list boundaries and levels, live page fields, linked contents, picture presentation, comments and column proportions at each step. The [file format guide](FILE_FORMATS.md) details the supported formatting, page setup and table features. Linked or remote media, comment replies and resolved state, formatting-only revisions, rich note formatting, multiple section layouts, arbitrary field instructions, embedded objects, macros, custom XML and full layout fidelity remain outside this subset. Unsupported structures are ignored, flattened to visible text where practical, or reported as generic document warnings.

## Fixtures

`crates/word-fixtures` contains generated fixtures only. JSON fixtures must use synthetic content, deterministic identifiers, and no real user documents. ODT and DOCX round-trip tests generate package bytes in memory from synthetic document data rather than checking binary user documents into the repository.

## Deferred Systems

The following are not part of the bootstrap implementation:

- Binary `.doc` import/export.
- Cloud sync and real-time collaboration.
- Runtime plugin execution.
- Downloadable asset stores.
- Deterministic pagination engine.
- Full document encryption.

Each requires an accepted ADR before implementation.

## Recorded transfers

[Paste](../apps/desktop/src/lib/editor.ts) and [drop](../apps/desktop/src/lib/revisionDrop.ts) share insertion construction. A same-editor move captures the selection at drag start. Its deletion and destination insertion form one transaction. A copy strips source identities. The window delivers drag events to the WebView, which blocks file drops before the editor can handle them.

[Projection](../apps/desktop/src/lib/documentProjection.ts) maps a pair of empty native inlines to adjacent paragraph attributes. They add no cursor positions. The before marker starts the right paragraph and the after marker ends the left. The ID, ordinal, author and creation time must agree. Clipboard HTML omits the markers.

[Core](../crates/word-core/src/tracked_paragraphs.rs) checks the completed batch, since the first block command can install one side before the next command installs its neighbor. It validates groups before resolution. Reject joins compatible neighbors only when this preserves paragraph formatting and bookmarks. Accept removes markers while retaining paragraphs. [Native ODT](../crates/word-odf/src/revisions.rs) keeps the group through save and reopen. See the [exchange limits](FILE_FORMATS.md#contents-and-review-in-writer).
