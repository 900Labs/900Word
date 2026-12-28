# Sprint 083 — Document compatibility and round-trip fidelity

**Implemented and tested locally on 28 December 2026.** The [Sprint 082 Word diagnostic](../COMPATIBILITY_TESTING.md#sprint-082-word-diagnostic) found four changes after Save As. This sprint follows each one from the DOCX package through a native ODT save and a second DOCX export.

## Results on the generated sample

| Feature | What changed | Result after Word and Writer saved separate copies |
| --- | --- | --- |
| Page number | Read supported run-based fields, including instructions split across runs. Keep one shared result format when available. | Page number and total pages remain live. Word also retains the live date. Writer’s localized date remains visible as text. |
| Contents | Match only the original generated style IDs and the two applications’ observed rewrites. Require a recognized title and contiguous, safely linked entries. | All three entries retain their original levels and heading destinations. |
| Image | Recognize neutral run properties and the exact generated caption layout. Preserve unrelated or edited paragraphs as editable text. | The centered image retains its attached caption, alternative text, scale and PNG bytes. |
| Columns | Export fixed layout with matching preferred table, grid and cell widths for supported proportions. | Both applications saved 25% / 25% / 50% columns. All nine cells and their presentation survived. |

The supported Word comment retained its body and anchor. Its empty automatic reference marker no longer generates a warning. [The external checks](../COMPATIBILITY_TESTING.md#sprint-083-docx-save-back) give versions, reproduction steps and observed limitations.

## Conversion rules

- The [DOCX reader](../../crates/word-docx/src/lib.rs) recognizes `PAGE`, `NUMPAGES` and `DATE` in supported headers and footers. It accepts a single `\* MERGEFORMAT` switch. Locked, nested, malformed or unsupported fields and mixed result formatting fall back to available visible runs with warnings.
- Edited contents rows retain their visible text and supported formatting. A row after a break in the group cannot introduce an invented title. Export still limits active links to unique supported targets.
- The [ODT reader](../../crates/word-odf/src/lib.rs) checks title, labels and link targets against the visible paragraph in one pass. Compact entry metadata is limited to 547,842 decoded bytes, derived from 512 entries, 240 Unicode characters per label, 64-byte bookmark IDs and JSON syntax. Invalid metadata leaves a visible paragraph with a warning.
- Tables without validated proportions keep automatic sizing. Import honors the actual saved grid. An older copy already resized by Word cannot recover its former proportions without an original.

## Verification and limits

The [generated tests](../../crates/word-fixtures/tests/docx_fidelity.rs) reconstruct a Word-style rewrite, check a 100-heading multilingual document across both formats and provide two opt-in checks for real Save As copies. Separate codec tests cover the 512-entry boundary, ambiguous labels, field failures, image layout exceptions, repeated column rounding and malformed metadata.

See [verification evidence](../RELEASE_EVIDENCE.md#sprint-083-document-fidelity) and the [format guide](../FILE_FORMATS.md). The full visual matrix remains open, especially visible nested numbering and images of realistic dimensions. Windows desktop testing, signing and older hardware were outside this sprint.
