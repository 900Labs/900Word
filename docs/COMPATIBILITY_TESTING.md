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

The generator creates a broad document, a [visual report](#sprint-084-visual-check) with landscape and portrait artwork, a [four-page field report](#sprint-085-multi-page-check), a [survey with pictures, notes and a table](#sprint-086-writer-odt-check) and [two versions of a report with contents and tracked edits](#sprint-087-contents-and-review).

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
- `900word-visual-sample.docx`, `900word-visual-sample.odt` and `900word-visual-sample.html`
- `900word-multipage-sample.odt`, `900word-multipage-sample.docx` and `900word-multipage-sample.pdf`
- `900word-writer-fidelity-sample.odt` and `900word-writer-fidelity-sample.docx`
- `900word-review-fidelity-sample.odt`, `900word-review-fidelity-sample.docx` and `900word-curated-sample.odt`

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

Open `900word-compatibility-sample.docx` in Word and choose Save As to create `word-copy.docx` in the updated DOCX format. For Writer, open the same original, save `writer-copy.docx` as Office Open XML Text. The current checks expect the [live short date](#sprint-084-visual-check) and [no even-page warning](#sprint-085-multi-page-check) in this Writer DOCX. Run either command independently.

```sh
WORD_GENERATED_DOCX_COPY=target/compatibility/word-copy.docx \
  cargo test --locked -p word-fixtures --test docx_fidelity generated_word_save_as -- --ignored
WRITER_GENERATED_DOCX_COPY=target/compatibility/writer-copy.docx \
  cargo test --locked -p word-fixtures --test docx_fidelity generated_writer_save_as -- --ignored
```

Keep the copies local. If an application update changes a result, compare the emitted field instructions, style IDs and grid with the original before revising the expectations.

## Sprint 084 visual check

On 28 December 2026, Word for Mac 16.118.1 and LibreOfficeDev Writer 26.8.0.0.alpha0 `2c87e51e` each saved new DOCX copies of three generated documents on macOS 27.3 arm64. The broad sample repeated the [Sprint 083 diagnostic](#sprint-083-docx-save-back). The illustrated report and a local photographic variant tested the shapes and numbers that a transparent pixel could conceal.

| Check | Observation |
| --- | --- |
| Numbering | Word’s page and Writer’s rendered pages showed **1. Survey the harbor**, indented **1. Trace the dawn skyline** and **2. Mark the waterline**, then **2. Record the highland view**. Inspect the page itself. Word’s accessibility tree reported sequential item positions. |
| Images | The centered 960 × 540 landscape and right-aligned 480 × 720 portrait kept their proportions at 200% and 175%. The sun and moon stayed round. Both captions followed their pictures. |
| Photographic variant | A separate generated 1536 × 1024 JPEG replaced the landscape. The lifebuoy remained circular and the picture stayed two inches wide. The header displayed `28/12/2026`, `12/28/2026` and `2026-12-28`. The footer showed `12/28/26`. These were live values on the test date. |
| Broad sample | Both copies retained page fields, links, picture metadata, the comment anchor and 25% / 25% / 50% columns. Writer’s short date now reopens as a live `M/d/yy` field. |
| Six saved copies | Each went through DOCX import, a native ODT save and reopen, DOCX export and reimport. List levels, image presentation and the live field types survived. Embedded image bytes matched the original inputs. Word returned no import warnings. Writer returned only `docx_even_page_regions_ignored`. |

Word opened read-only originals and prompted about converting to the updated format on Save As. No repair prompt appeared. The originals remained unchanged. Writer used an isolated profile and the Office Open XML Text filter. We compared Writer’s PDF renderings of the original DOCX, original ODT and saved DOCX. Headless checks cannot determine whether an interactive dialog appears.

We also rendered the native ODT and the re-exported DOCX from each of the six copies. Each output had one page. Poppler 26.09.0 (`pdftoppm -r 200 -singlefile -png`) produced 12 page images. All 12 matched the corresponding original rendered by Writer in the same format, byte for byte with `cmp`. This comparison uses the same machine, fonts and date. It does not imply identical layout across applications.

### Repeat the visual check

1. Run the [generator and basic checks](#repeat-these-checks). Open `900word-visual-sample.docx` in each suite. Save separate DOCX copies in `target/compatibility`. Keep the originals unchanged.
2. Check both numbered children, the return to the parent level, the circles, the captions and the short date. Open the generated ODT in Writer for a second visual comparison.
3. Run this command once per saved copy, substituting its path. Compare the rendered page as well as the field and list assertions. A report of re-encoded media calls for a visual comparison.

```sh
VISUAL_GENERATED_DOCX_COPY=target/compatibility/visual-copy.docx \
  cargo test --locked -p word-fixtures --test docx_fidelity generated_visual_save_as -- --ignored --nocapture
```

The repeatable fixture uses two original PNG illustrations. The photographic check used a separate local variation with an original generated JPEG and the three extra dates in the header. No binary inputs or external copies are required by the default tests. The [basic PDF writer](adr/006-pdf-export-strategy.md) embedded the JPEG at equal horizontal and vertical resolution and used its usual placeholder for the portrait PNG. A Writer-rendered PDF exercises a different renderer.

This check covered short generated reports. Sprint 085 extends it to explicit page breaks and Writer ODT saves. Arbitrary numbering templates and date locales, physical print output and the wider interactive matrix remain open.

## Sprint 085 multi-page check

On 28 December 2026 we tested [the generated estuary report](../crates/word-fixtures/src/lib.rs) on macOS 27.3 arm64 at the [Sprint 085 code revision](RELEASE_EVIDENCE.md#sprint-085-multi-page-reports). All three generated originals matched the clean build byte for byte. The report uses 180 × 240 mm paper with 18 mm left, 16 mm right and 20 mm top and bottom margins. Three explicit breaks separate four body paragraphs.

| Page | Body starts with | Header | Footer |
| --- | --- | --- | --- |
| 1 | TIDELINE | First header and a live `dd/MM/yyyy` date | First footer · Page 1 of 4 |
| 2 | REEDBANK | Even header | Even footer · Page 2 of 4 |
| 3 | GRAVELBAR | Odd header | Odd footer · Page 3 of 4 |
| 4 | WATCHPOST | Even header | Even footer · Page 4 of 4 |

### Application evidence

- **LibreOfficeDev Writer 26.8.0.0.alpha0, build `2c87e51e`.** Headless Save As and PDF render checks preserved the sequence in the original ODT and DOCX and the two saved copies. Headless checks cannot establish whether an interactive session would display a repair prompt.
- **Microsoft Word for Mac 16.118.1.** The DOCX opened in Compatibility Mode without a repair prompt. Save As displayed a format upgrade notice. The updated copy still showed four pages with first, even, odd and even headers. Word added three empty `w:lastRenderedPageBreak` hints. Reimport retained exactly the three explicit breaks.
- **900Word.** The [structural tests](../crates/word-fixtures/tests/multipage_fidelity.rs) compare body order, breaks, page setup, both switches, the six editable regions and live fields after external import, native ODT save and reopen, and another DOCX conversion. Both DOCX inputs and all native reopens passed without warnings. Writer’s broad and illustrated DOCX samples also passed without the earlier even-page warning. The date cache can refresh from `06/02/2026` on open.
- **Writer ODT import.** Only the first import of this report produced three `odt_unsupported_element` diagnostics for `scripts`, `font-face-decls` and `sequence-decls`. The test checks the exact set. These skipped declarations keep the original path protected. Save to a separate file. Other documents and Writer versions can produce other warnings.

### Repeat the four-page check

Run the [generator](#required-fixture-set) from the root. Open the original DOCX in Word and save the updated format as `target/compatibility/word-report.docx`. With `soffice` available, use fresh output directories for each run. These commands create two independent Writer copies and render both to PDF.

```sh
base=target/compatibility
name=900word-multipage-sample
mkdir -p "$base"/writer "$base"/odt-pdf "$base"/docx-pdf
soffice --headless --convert-to odt:writer8 --outdir "$base/writer" "$base/$name.odt"
soffice --headless --convert-to 'docx:Office Open XML Text' --outdir "$base/writer" "$base/$name.docx"
for kind in odt docx; do
  soffice --headless --convert-to pdf --outdir "$base/$kind-pdf" "$base/writer/$name.$kind"
  pdftotext -layout "$base/$kind-pdf/$name.pdf" -
done
WRITER_MULTIPAGE_ODT_COPY="$base/writer/$name.odt" \
WRITER_MULTIPAGE_DOCX_COPY="$base/writer/$name.docx" \
WORD_MULTIPAGE_DOCX_COPY="$base/word-report.docx" \
  cargo test --locked -p word-fixtures --test multipage_fidelity -- --include-ignored
```

Without Word, set the two Writer variables and run `cargo test --locked -p word-fixtures --test multipage_fidelity generated_writer -- --ignored`. Without either suite, omit the variables and run `cargo test --locked -p word-fixtures --test multipage_fidelity`. That verifies native conversion only.

### What the additional comparisons measured

We varied the same four paragraphs in ten local controls. We checked both options on, both off with stored text, first only, even only, blank first, blank even, regular only on odd pages, text only on even pages, a blank first header with a blank even footer, and no regions. For each layout we compared 15 PDFs.

| Renderer | PDFs per layout |
| --- | --- |
| 900Word | The original and the two reimported Writer copies, three PDFs |
| Writer | Original ODT and DOCX, then the two Writer saves, four PDFs |
| Writer after conversion through 900Word | Each of the two Writer inputs exported to both formats and rendered before and after a second Writer save, eight PDFs |

Poppler 26.09.0 checked all 600 pages for paper size, paragraph placement, the expected header and footer or blank, and visible page numbers and totals. On the full report, `pdftoppm -r 150` also produced 24 identical page comparisons against the corresponding Writer-rendered original. Each format had its own baseline, one Writer save and two 900Word re-exports. The comparison used the same fonts, machine and date. The ten variations were local experiments. The checked-in generator reproduces the full report.

Separate ODT controls placed TIDELINE on page 2 or 3 after one or two opening blanks. A repeated and trailing break control produced A, B, blank, C, blank. We also verified all four supported live numeric date styles across Writer ODT rewrites. The illustrated control preserved levels 1, 2, 2, 1, but reimport lost picture scale, alignment and alternative text and treated captions as ordinary text. The broad ODT still reported table and note limitations. [Sprint 086](#sprint-086-writer-odt-check) repeats these checks on fresh originals and saved copies.

## Sprint 086 Writer ODT check

On 28 December 2026 we used LibreOfficeDev Writer 26.8.0.0.alpha0, build `2c87e51e`, on macOS 27.3 arm64. The inputs were generated locally. Headless Save As checks do not establish interactive repair behavior. Keep the originals and save each conversion separately.

| ODT input | Result after Writer Save As and 900Word conversion |
| --- | --- |
| Harbor and Highlands Survey Notes | Both PNG payloads, descriptions and attached captions survived. The harbor stayed centered at 200% and the valley right-aligned at 175%. The three columns retained 25/25/50 proportions and all nine cells. The footnote and endnote stayed attached to the correct runs with Writer citations `1` and `i`. |
| Broad report | Three linked contents entries remained visible on separate lines. Paragraph spacing stayed at 2 mm above and 3 mm below. Bold, blue foreground and yellow highlighting survived. The contents became linked prose, and the same page appearance cannot establish editable revision history. |
| Illustrated report | Both pictures retained placement and descriptions. The decimal list kept levels 1, 2, 2, 1. |
| Four-page field report | The first, even, regular and even header/footer sequence and the three explicit page breaks matched the [prior check](#sprint-085-multi-page-check). |

The [tests](../crates/word-fixtures/tests/writer_fidelity.rs) check model structure independently of rendering. They cover a native ODT save and reopen of both the survey and broad report. The survey also goes through 900Word DOCX export and reimport. A separate control kept 20/35/45 proportions after two Writer saves. Writer can renumber note IDs and citations. Old copies that already lost their descriptions or caption markers cannot recover those fields by inference.

For each of the four ODTs we rendered the original, the Writer Save As, the native ODT made by importing that copy, and a second Writer save of the native ODT. Poppler `pdftotext -layout` matched across the four stages. At 144 dpi, `pdftoppm` produced identical pixels relative to the original for all 24 comparisons across eight source pages. This comparison uses Writer at every rendering stage on the same host. It does not compare the lightweight 900Word PDF exporter to Writer.

The four Writer inputs each raised three `odt_unsupported_element` diagnostics for `scripts`, `font-face-decls` and `sequence-decls`. **Save As** still protects the original. The survey and broad report reopened without warnings after native save. See [the format limits](FILE_FORMATS.md#writer-odt-pictures-tables-and-notes).

### Repeat the Writer ODT check

Run the [generator](#required-fixture-set) on a fresh output directory with Cargo, Writer and Poppler available. From the repository root, create separate copies and run the external tests.

```sh
base=target/compatibility
out="$base/writer-086"
mkdir -p "$out/copies" "$out/source-pdf" "$out/copy-pdf"
soffice --headless --convert-to odt:writer8 --outdir "$out/copies" "$base"/900word-*-sample.odt
soffice --headless --convert-to pdf --outdir "$out/source-pdf" "$base"/900word-*-sample.odt
soffice --headless --convert-to pdf --outdir "$out/copy-pdf" "$out"/copies/*.odt
WRITER_FIDELITY_ODT_COPY="$out/copies/900word-writer-fidelity-sample.odt" \
WRITER_GENERATED_ODT_COPY="$out/copies/900word-compatibility-sample.odt" \
cargo test --locked -p word-fixtures --test writer_fidelity -- --include-ignored
```

For the second conversion, import each Writer ODT in 900Word and choose **Save As** in a new directory. Repeat the Writer save and render commands on those copies. Use `pdftotext -layout` to compare lines and `pdftoppm -r 144` to compare the resulting page images by page number. Opening the generated files in another office suite or using other fonts may produce different results.

## Sprint 087 contents and review

On 28 December 2026 we used headless LibreOfficeDev Writer 26.8.0.0.alpha0, build `2c87e51e`, on macOS 27.3 arm64. [The new tests](../crates/word-fixtures/tests/review_fidelity.rs) check how the document edits after a Save As. The [broader suite](../crates/word-fixtures/tests/writer_fidelity.rs) now requires an editable index and pending revisions in the broad report as well.

| ODT sample | Verified after Writer Save As and a native reopen |
| --- | --- |
| Creek Crossing Maintenance Plan | Three linked entries in heading order. Recording stayed on. The deletion of “Monday afternoon” and insertion of “Tuesday morning” stayed independently reviewable. The bold and plain parts of the insertion remained one change. |
| Curated Creek Crossing | “Field crew quick reference” had two rows. “Where to leave the key” at level 1 went to Reporting and handover. “Site access” at level 3 went to Access and staging. The middle heading was still in the body. |
| Broad report | The three links from the earlier test now belong to a contents block. Check recorded text, grouping, paragraph spacing, bold and colors as well as visible labels. |
| Illustrated report, survey and four-page report | Retained the page layouts from [Sprint 086](#sprint-086-writer-odt-check). The survey and four-page report also passed the external model checks. |

Both Creek Crossing tests exercised another label and ordering change, a heading rename and refresh, removal and separate revision decisions after native reopen. The generated index test also converted through DOCX. Its two styled insertion runs received separate IDs in DOCX. Writer replaced the original ODT revision IDs but retained the tested authors, timestamps, text and grouping. Save As alone does not demonstrate Writer’s **Update Index** behavior.

All six Writer ODT copies reported skipped `scripts`, `font-face-decls` and `sequence-decls`. The three indexed copies also reported `section-properties` on a Writer section style. The native app protects the original and offers Save As. No diagnostic was waived. The generated native review copies reopened cleanly.

### Repeat the contents and review check

Run from the root with a local Writer installation. Keep the input and output directories separate. Use fresh output directories for each version of the program.

```sh
base=target/compatibility
cargo run --locked -p word-fixtures --example generate_compatibility_artifacts -- "$base"
out="$base/writer-087"
mkdir -p "$out"
soffice --headless --convert-to odt:writer8 --outdir "$out" "$base"/900word-*-sample.odt
WRITER_REVIEW_ODT_COPY="$out/900word-review-fidelity-sample.odt" \
WRITER_CURATED_ODT_COPY="$out/900word-curated-sample.odt" \
WRITER_GENERATED_ODT_COPY="$out/900word-compatibility-sample.odt" \
WRITER_FIDELITY_ODT_COPY="$out/900word-writer-fidelity-sample.odt" \
cargo test --locked -p word-fixtures --test review_fidelity --test writer_fidelity -- --include-ignored --skip writer_update_index
```

Save the Writer copies as new native ODT files in 900Word. Save those once more in Writer, then repeat the checks on the second Writer copies. Compare the original with all three stages using `pdftotext -layout` and per-page `pdftoppm -r 144` output. The six inputs have ten pages in total. The 30 page comparisons matched text and 144 dpi rasters using Poppler 26.09.0 and a fresh Writer profile per PDF.

In an earlier batch, Writer assigned different colors to revision authors depending on which file opened first. The text and occupied pixels matched. To reproduce the isolated comparison, pass a fresh `-env:UserInstallation=file:///absolute/path/to/unused-profile` to each `soffice --headless --convert-to pdf` invocation and render one file per invocation. Use a valid local file URL. Keep the original display difference in the test report if testing in a reused profile.

These checks cover generated reports, a fixed build and available fonts. See [Update Index](#sprint-088-writer-update-index) for explicit recalculation. Recheck page-number templates, nested revisions, overlapping changes, other suite versions and physical output separately.

## Sprint 088 Writer Update Index

Perform this separately from [Save As](#sprint-087-contents-and-review). A stale index can retain old labels even when a heading changes. Use only the freshly generated reports with [this driver](../scripts/check-writer-index.py), a local `soffice` executable and a Python interpreter with LibreOffice’s UNO bindings. On the tested Debian environment these came from `libreoffice-writer` and `python3-uno`. The driver creates a private pipe, temporary profile and new output directory.

```sh
base=target/compatibility
cargo run --locked -p word-fixtures --example generate_compatibility_artifacts -- "$base"
out="$base/writer-updated-088"
python3 scripts/check-writer-index.py "$base" "$out"
WRITER_UPDATED_ODT_COPY="$out/900word-review-fidelity-sample.odt" \
WRITER_UPDATED_CURATED_ODT_COPY="$out/900word-curated-sample.odt" \
cargo test --locked -p word-fixtures --test review_fidelity writer_update_index -- --ignored
```

The driver temporarily suspends recording, appends “ for June” to the level-two heading “Survey window”, verifies that the index is stale, updates the index, restores recording and saves copies. To test interactively, perform those steps in Writer with **Update Index**, then run the same Rust test against the two copies.

| Report | Before recalculation | After recalculation |
| --- | --- | --- |
| Review | Heading-based rows with the old name | The renamed heading is the second link at level two. |
| Curated | Two custom rows omit that heading | “Field crew quick reference” remains. All three headings return in outline order. |

Both the macOS LibreOfficeDev 26.8.0.0.alpha0 build `2c87e51e` and Debian Writer 7.4.7.2 produced editable rows with the original heading bookmarks, one insertion and one deletion. The Mac run changed the heading in the generated XML before executing Writer’s `.uno:UpdateCurIndex`. The Debian run edited the heading through UNO. Debian Writer saved one midnight timestamp as a date alone. Both runs retained the four expected import warnings and native Save As protection.

Render both updated ODTs and their fresh 900Word ODT copies in the same version of Writer with one new profile per input. The [observed differences](RELEASE_EVIDENCE.md#sprint-088-paste-drag-and-writer-update-index) matter even when the words match. Also check that all three links land on their headings and that a second edit, refresh, removal and both review outcomes work after native reopen.

A separate structural paste test saved an ODT with a blank middle paragraph. Writer retained the visible paragraphs but removed the private review information. Finish review in 900Word before exchange.
