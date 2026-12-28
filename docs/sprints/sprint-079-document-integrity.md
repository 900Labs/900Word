# Sprint 079 — Preserve content across editing and conversion

## Scope and decisions

Keep edits reversible and preserve supported content where model and file formats meet. ODT remains the native format. A DOCX import starts an unsaved document and Export writes a converted copy.

## Deliverables

- A projected editor transaction submits a single validated command batch. The core stages edits, prunes unreferenced comments and notes against the final result and records one undo entry. Failed and sanitized no-op batches preserve the original document and history.
- Find uses valid UTF-16 boundaries in the original text after Unicode case conversion. Spelling uses a live text-and-position snapshot including blank paragraphs and atom boundaries. Late results and stale suggestions cannot overwrite a newer edit.
- The model removes unsupported XML characters and the editor discards invalid-only clipboard text without deleting the current selection. Native and selection counts use the same NFC-based approximation for unspaced scripts. The source text retains its original normalization.
- Native ODT and DOCX preserve numeric XML references in supported text. ODT also preserves the five predefined entities. Visible section blocks flatten with a warning. Hidden and conditional sections are left out with a warning. Unsupported point annotations are reported. Generated range comment IDs avoid collisions with existing identifiers.
- ODT emits standard column declarations, page-region bindings and visible captions. Disabled first-page content remains inactive. Empty directory entries in external ZIP files pass the same path and mode checks and must contain no payload.
- DOCX imports supported text in content controls and smart tags, including wrapped cells and page regions. Control metadata is flattened. Empty paragraphs keep their position. Repeated images get distinct drawing IDs while sharing media.
- The desktop, ODT and DOCX readers share bounded JPEG dimension parsing and accept valid marker fill bytes. The local image dimension and metadata controls remain in effect.

## Validation

- [Split, round-trip and undo](../../crates/word-fixtures/tests/editor_roundtrip.rs) verifies actual comment and footnote bodies after reopening. Core tests cover joins, rollback, redo and intentional pruning.
- Mounted Chromium and WebKit tests with simulated IPC covered `İa😀a`, stale spelling, blank paragraphs, mixed marks, invalid paste and one-batch note insertion. Japanese selection and document counts now agree.
- Generated ODT fixtures exercised visible and hidden sections, collision and point cases and externally rendered three-column tables. Both padded and ordinary 16 × 12 JPEGs passed all three import paths.
- DOCX probes retained the two-by-two cell shape and header order, both empty paragraphs and two drawing IDs with a single image. The [compatibility fixture](../../crates/word-fixtures/src/lib.rs) now checks an actual comment anchor and body and a note through both codecs.

## Follow-ups

External writers can change column widths, convert a caption to a paragraph or turn a note into text. Keep the original file and check import warnings. Word counting is an estimate, particularly for languages that require segmentation. See the [format guide](../FILE_FORMATS.md) and [output qualification](sprint-080-output-qualification.md).
