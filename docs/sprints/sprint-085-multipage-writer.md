# Sprint 085 — Multi-page reports and LibreOffice Writer

**28 December 2026 · Local development branch.** A four-page report now keeps its opening page, alternating headers and footers, live fields, hard page breaks and custom paper dimensions through LibreOffice Writer Save As and a second 900Word conversion.

## Using the feature

In **Settings → Headers and footers**, enable **Different even pages**. Enter the text for pages 2 and 4 and add page fields as needed. Enable **Different first page** for a separate opening pair. Select **Apply Headers and Footers**. One undo restores the entire previous set.

An empty override leaves that area blank. To show the same footer on both sides, enter it in both footer boxes. Turning an option off preserves its text in the ODT. Clear unwanted text before sharing the file. The [format guide](../FILE_FORMATS.md#multi-page-headers-footers-and-page-breaks) covers print and export behavior.

## Results and decisions

| What we checked | What changed |
| --- | --- |
| First, even, odd and even pages | The [model](../../crates/word-core/src/lib.rs) handles two independent options. [PDF](../../crates/word-export/src/lib.rs) selects by original page after pagination, including automatic overflow. A range of pages 2–3 still reads 2 of 4 and 3 of 4. |
| Blank headers and footers | Writer merged or dropped self-closing regions in five of ten controls. [ODT export](../../crates/word-odf/src/lib.rs) now writes an empty paragraph in a blank active region. The corrected controls passed on all 40 source pages and their converted copies. |
| Hard page boundaries | Writer recalculates soft breaks and ignores a break before the first paragraph. Named break paragraphs preserve explicit breaks. A blank opening paragraph preserves a leading break. Separate trials covered one and two opening blanks, consecutive breaks and a trailing blank. |
| Paper and fields | The [layout reader](../../crates/word-odf/src/page_layout.rs) resolves the master’s named layout and rounds Writer’s fractional lengths to millimetres. Four supported numeric date formats and simple nested decimal lists survived Writer’s style renaming. |
| Word and Writer DOCX | The [DOCX reader](../../crates/word-docx/src/lib.rs) checks the linked even-page setting independently of first-page references. It ignores Word’s empty rendered-break hints while preserving all three hard breaks. Both DOCX copies reopened without warnings. |

The [compatibility check](../COMPATIBILITY_TESTING.md#sprint-085-multi-page-check) describes the generated documents, application versions, expected warnings, rendering comparisons and reproduction steps. The [verification record](../RELEASE_EVIDENCE.md#sprint-085-multi-page-reports) covers the clean build, desktop editing, Rust 1.88 and Linux.

## Limits and follow-up

Writer’s ODT still triggers three unsupported declaration warnings, so Save asks for a separate file. Keep the original. Multiple master pages, complex section inheritance, exact pagination across applications and physical printing remain outside these checks. Browser print shows each enabled variant once per section.

Prioritize Writer ODT picture scale, alignment, alternative text and caption attachment next. The illustrated ODT retained its numbered list but lost picture presentation data on reimport. Follow with table widths and notes. Hands-on Windows testing, Windows and macOS signing and older physical hardware remain deferred.
