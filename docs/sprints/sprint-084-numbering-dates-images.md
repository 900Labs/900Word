# Sprint 084 — Nested numbering, formatted dates and image proportions

**28 December 2026 · Local development branch.** [Sprint 083](sprint-083-document-fidelity.md) showed that a list could retain its levels while Word hid a child number. Writer also turned a date into ordinary text, and a one-pixel image could not expose distortion. This sprint checks what readers see and what the next editor can still change.

## Results

| Feature | Behavior | Evidence |
| --- | --- | --- |
| Numbering | Two numbered children appear under the first parent. The second parent is numbered 2. Child numbering restarts under each parent and separate lists start again. | Word for Mac and Writer rendered both children. An automated conversion covers eight levels and two consecutive lists. |
| Dates | Choose Default or one of four numeric patterns in **Settings → Headers and footers → Date format**. Click **Date** for the target region, then **Apply Headers and Footers**. Existing fields keep their format. | The native workflow saves a formatted footer, reloads it and checks the field and the editor token. Both applications returned live fields for all four explicit patterns. |
| Pictures | A landscape JPEG or PNG and a portrait PNG keep their proportions. The captions follow the picture alignment. | Both suites preserved image bytes, alternative text, scale, alignment and caption association. The lifebuoy, sun and moon stayed round. |

We tested three generated reports in Word and Writer. The six returned DOCX copies went through native ODT save and reopen, DOCX export and a second import. All 12 Writer-rendered output pages matched the corresponding original page at 200 dpi. The [compatibility guide](../COMPATIBILITY_TESTING.md#sprint-084-visual-check) gives versions, comparisons, warnings and reproduction steps. The [verification record](../RELEASE_EVIDENCE.md#sprint-084-numbering-dates-and-images) covers builds and automated tests.

## Decisions and limits

- **Numbers.** The [DOCX writer](../../crates/word-docx/src/lib.rs) uses Word’s default parent restart. Explicit restart tags hid child markers in the Word comparison. Writer sometimes restarts only the first item using a separate numbering instance. A deeper item from the same base template can rejoin it. Two different root instances stay separate.
- **Editor and exports.** The editor stores levels on sibling items. WebKit continued to display a flat sequence with CSS counters, so the view uses native list-item values. ODT uses nested lists. HTML and print HTML nest list elements. TXT and PDF count siblings independently. The [conversion tests](../../crates/word-fixtures/tests/docx_fidelity.rs) cover the eight levels shared by the editor and ODT. DOCX supports a ninth level.
- **Dates.** `M/d/yy`, `MM/dd/yyyy`, `dd/MM/yyyy` and `yyyy-MM-dd` map to distinct [model fields](../../crates/word-core/src/lib.rs). Known Writer separator escapes are accepted. Generated fields use the UTC modification date as their formatted cache. Live dates can refresh on reopening. Default preserves the existing unformatted behavior. Unsupported instructions and unrecognized named ODT styles keep available visible text.
- **Pictures.** At 100%, the longer side measures one inch. Both package writers derive the other side from the pixel ratio. DOCX still imports bounded legacy squares. Crops, rotation, floating objects and arbitrary dimensions remain outside the [supported subset](../FILE_FORMATS.md#numbering-dates-and-pictures). The lightweight PDF writer embeds supported JPEGs and still uses placeholders for PNGs.

## Follow-up

Prioritize Writer’s ODT Save As behavior and multi-page documents with different first, default and even-page regions. Writer’s DOCX copies still produce `docx_even_page_regions_ignored`. The wider interactive matrix remains open. Hands-on Windows testing, macOS and Windows signing, and physical older hardware remain deferred.
