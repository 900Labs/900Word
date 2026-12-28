# Compatibility Testing

900Word must not claim broad office-suite compatibility from unit tests alone. This matrix is the release evidence process for external applications.

## Scope

Run this matrix before making public claims such as "opens in Word", "works in Google Docs", or "compatible with ONLYOFFICE". Unit and golden tests remain required, but this manual matrix records how exported and round-tripped files behave in real applications.

## Privacy Rules

- Use generated 900Word documents or sanitized placeholder documents only.
- Do not use real user, customer, school, NGO, legal, medical, financial, or personal documents.
- Keep generated artifacts out of Git, such as under `target/compatibility/` or another ignored local scratch folder.
- Do not commit exported `.odt`, `.docx`, `.pdf`, `.html`, screenshots, app logs, or suite-specific recovery files.
- Do not record local paths, usernames, hostnames, account names, cloud URLs, private filenames, personal handles, or machine identifiers in notes.
- Google Docs testing must use a generated placeholder document only and must not be used as evidence for any cloud feature in 900Word.

## Required Fixture Set

Create the fixtures from generated or placeholder content:

The repository includes a generated broad-coverage sample for the first manual pass:

```bash
cargo run -p word-fixtures --example generate_compatibility_artifacts -- target/compatibility
```

The command writes only generated placeholder artifacts under the ignored `target/compatibility/` directory:

- `900word-compatibility-sample.odt`
- `900word-compatibility-sample.docx`
- `900word-compatibility-sample.txt`
- `900word-compatibility-sample.html`
- `900word-compatibility-sample.print.html`
- `900word-compatibility-sample.pdf`

Regenerate these artifacts from the release candidate commit being tested. Do not edit generated artifacts to include real content. Use additional generated or sanitized placeholder documents when a release claim needs a workflow-specific fixture beyond the broad sample.

| Fixture | Required Content | Native Source |
| --- | --- | --- |
| Formal letter | title, paragraphs, date, footer/page number | generated template or placeholder document |
| School report | H1-H3 headings, TOC, page numbers, image with alt/caption, table, footnote | generated placeholder content |
| CV/resume | styles, lists, links, section headings | generated template |
| NGO/project report | table, image, comments, tracked changes, header/footer | generated placeholder content |
| Review document | comments, tracked insertions/deletions, footnote/endnote | generated placeholder content |
| DOCX received document | simple `.docx` imported into 900Word and exported back | generated DOCX fixture only |

## Applications

Record exact application versions. Do not mark an application as passing without opening the file and checking visible content.

| Application | Formats | Required Result |
| --- | --- | --- |
| LibreOffice Writer | `.odt`, `.docx`, `.pdf`, `.html` | opens without repair prompt; supported content visible; documented degradations match file-format docs |
| Microsoft Word | `.docx`, `.pdf` | opens without repair prompt; supported content visible; no private metadata surfaced |
| Google Docs | `.docx`, `.html`, `.pdf` | imports generated placeholder files acceptably; no 900Word cloud or sync claim is made |
| ONLYOFFICE Desktop Editors | `.docx`, `.odt`, `.pdf` | opens without repair prompt; supported content visible; documented degradations match file-format docs |

## Result Values

- `pass`: supported content appears as expected and no repair/privacy issue is observed.
- `degraded-documented`: unsupported behavior is visible but already documented in `docs/FILE_FORMATS.md`.
- `fail`: content loss, corruption, repair prompt, private metadata exposure, or undocumented degradation.
- `not-run`: no evidence yet.

## Evidence Template

Use this template in release notes or a release issue. Keep paths generic.

```md
## Compatibility Evidence

Commit: <commit-sha>
900Word package/test artifact: <artifact-name-or-run-id>
Tester: <non-identifying role or reviewer label>
Date: YYYY-MM-DD
Operating system: <generic OS/version>

| Fixture | Format | Application/version | Result | Notes |
| --- | --- | --- | --- | --- |
| School report | `.docx` | LibreOffice Writer <version> | pass | Supported headings, TOC text, table, image, note visible. |
| School report | `.docx` | Microsoft Word <version> | not-run | Not yet tested. |
```

## Release Gates

- Source-only releases may ship with `not-run` external applications if public wording avoids broad compatibility claims.
- Binary releases should include at least one local office-suite pass for `.odt`, `.docx`, and `.pdf`.
- Do not claim Microsoft Word, Google Docs, LibreOffice, or ONLYOFFICE compatibility unless the matching matrix row is `pass` or `degraded-documented` for the release candidate.
- Any `fail` result must either block the release or be documented as a known limitation before release notes are published.

## Sprint 081 local diagnostic

On macOS 27.3 arm64, the generated compatibility sample from `99b25d5c8b` was opened locally with the following results. This diagnostic covers one sample and a visible-image control. It leaves the full interactive matrix above open.

| Reader | What was verified | Limits observed |
| --- | --- | --- |
| Microsoft Word 16.118.1 for Mac | Read-only DOCX open with repair mode off. The object model found the heading, caption and column labels, one 3 × 3 table, one footnote, two revisions and the exact generated comment text. | No save-back, visual layout or PDF acceptance. |
| LibreOfficeDev 26.8.0.0.alpha0 `2c87e51e` | Headless ODT, DOCX and HTML open, save as a separate copy, reopen and render. Visual comparison of pages rendered with Poppler 26.09.0 confirmed headings, nine cells in order, caption, note text and pending deleted text. | ODT and DOCX were each one page. HTML took two pages and produced a companion image on save. No interactive repair dialog check. |
| macOS AppKit `textutil` | Plain text extraction recovered all nine cells and the caption in all three formats. | Extraction omitted ODT and DOCX page regions and note bodies, plus the DOCX deleted run. |

When 900Word reopened the LibreOffice copies, ODT retained the anchored comment and live footer fields but lost list nesting, table widths and fills, some image presentation, and structured contents, note and revision data. DOCX retained nested lists, table widths and fills, the comment, note, revisions and image alt text. Its caption association, image alignment, structured contents and live footer fields were lost.

HTML is export-only in 900Word. The default HTML conversion produced ODF Text Web, which the native reader rejected. Choosing the Writer HTML import filter produced standard ODT that opened with warnings. Keep the original when testing conversions and check the visible copy for pending deletions.

## Sprint 082 Word diagnostic

Microsoft Word 16.118.1 on macOS 27.3 opened a fresh generated DOCX read-only. The object model confirmed a 3 × 3 table, one footnote with the expected body, one comment with its exact text and anchor, and two revisions. The original file stayed byte-identical.

After the automated Save As attempt timed out, Word’s native Save As dialog wrote a separate DOCX in the updated format. The input checksum remained unchanged. The copy had a different checksum and passed ZIP integrity checks. The 900Word codecs at `3890ce72ef` reopened that copy and converted it to ODT.

| Feature | What came back from Word |
| --- | --- |
| Structure | All three headings and bookmarks, the nested list and all nine cells in order. The contents title and three entries became ordinary text. |
| Table and image | Cell fills and alignment, identical PNG bytes, alt text and scale survived. Column proportions changed from 250/250/500 to 129/237/634. The image lost centering and the caption became a separate paragraph. |
| Review | The footnote, anchored comment body and state, insertion, deletion and untracked separator survived. DOCX import warned about reduced comment content and inline metadata. |
| Footer | Word rewrote `PAGE` as a complex field. 900Word imported its cached number as text. `NUMPAGES` and `DATE` remained live. |

The subsequent native ODT reopen preserved the two revisions and plain separator without further warnings. It retained the losses already present after DOCX import. This checks one generated copy. Visual layout, repair prompts, PDF output and the full interactive matrix remain open.

A separate control converted the original DOCX directly to ODT. It exposed a reader bug that marked a plain separator as inserted. Closing a body span now ends its revision context. A fresh conversion and reopen preserved both revisions with a plain separator and no warnings. Existing files that explicitly mark the wrong text still need review.

## Sprint 083 DOCX save-back

On 28 December 2026, two applications saved separate DOCX copies of the generated sample on macOS 27.3 arm64. The regenerated source at `2abc751c2c` matched the input byte for byte. The [fidelity tests](../crates/word-fixtures/tests/docx_fidelity.rs) compare the imported model, a native ODT save and reopen, and a DOCX re-export and reimport.

| Check | Word 16.118.1 for Mac | LibreOfficeDev 26.8.0.0.alpha0 `2c87e51e` |
| --- | --- | --- |
| Save As | Opened read-only and saved a new copy in the updated format. Word warned that layout could change. No repair prompt appeared. The original stayed unchanged. | Headless Writer used a separate profile and the Office Open XML Text filter. Interactive dialogs were outside this check. |
| Footer | Live page number, page count and date. | Live page number and page count. Writer added a date format switch. The displayed date survived as text. |
| Contents | Title and three entries at levels 1, 2 and 2, each linked to its heading. | Same three links, levels and title. |
| Picture | Centered with an attached caption, original PNG, alternative text and 125% scale. | Same result, with no duplicate caption paragraph. |
| Table | All nine cells in order, matching presentation and 25% / 25% / 50% columns. | Same values and proportions. |
| Comments and warnings | Body and anchor survived. No import warnings. | Body and anchor survived. Import reported `docx_even_page_regions_ignored` and `docx_field_degraded`. |

Both files contained a `2268/2268/4536` grid in twips. The earlier [Sprint 082 copy](#sprint-082-word-diagnostic) already contained `656/1199/3217`. Its page number, contents and picture presentation now import correctly, but its saved proportions still map to `129/237/634` per mille. The importer cannot infer the previous dimensions.

Word displayed one page with the header, contents, caption, table, review marks, footnote and footer. The second-level task lacked a visible number although the returned list retained levels 1, 2 and 1. Image placement was checked in the model because the sample uses a transparent pixel. The full interactive matrix, including visual layout, remains open.

### Repeat these checks

Run the following from the repository root. Use only the generated sample and save each copy under a new name in the ignored output directory.

```sh
cargo run --locked -p word-fixtures --example generate_compatibility_artifacts -- target/compatibility
cargo test --locked -p word-fixtures --test docx_fidelity
```

Open `900word-compatibility-sample.docx` in Word and choose Save As to create `word-copy.docx` in the updated DOCX format. For Writer, open the same original, save `writer-copy.docx` as Office Open XML Text and substitute the displayed footer date below. The opt-in tests target the versions and outcomes above. Run either command independently.

```sh
WORD_GENERATED_DOCX_COPY=target/compatibility/word-copy.docx \
  cargo test --locked -p word-fixtures --test docx_fidelity generated_word_save_as -- --ignored
WRITER_GENERATED_DOCX_COPY=target/compatibility/writer-copy.docx WRITER_CACHED_DATE='12/28/26' \
  cargo test --locked -p word-fixtures --test docx_fidelity generated_writer_save_as -- --ignored
```

Keep the copies local. If an application update changes a result, compare the emitted field instructions, style IDs and grid with the original before revising the expectations.
