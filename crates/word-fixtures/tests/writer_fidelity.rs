use std::io::{Cursor, Read};
use word_core::{
    AssetRef, Block, Document, Inline, InlineNoteReference, NoteKind, Table, TrackedChangeKind,
};
use word_docx::{read_docx_bytes, write_docx_bytes};
use word_fixtures::{compatibility_sample, writer_fidelity_sample};
use word_odf::{read_odt_bytes, read_odt_bytes_with_limits, write_odt_bytes, PackageLimits};
use zip::ZipArchive;

mod support;

const WRITER_DECLARATION_WARNINGS: [(&str, &str); 3] = [
    (
        "odt_unsupported_element",
        "Unsupported ODT element 'font-face-decls' was ignored during import",
    ),
    (
        "odt_unsupported_element",
        "Unsupported ODT element 'scripts' was ignored during import",
    ),
    (
        "odt_unsupported_element",
        "Unsupported ODT element 'sequence-decls' was ignored during import",
    ),
];

#[test]
fn generated_odt_preserves_writer_fidelity_sample() {
    let expected = writer_fidelity_sample();
    let bytes = write_odt_bytes(&expected).expect("generate native source ODT");
    let imported = read_odt_bytes(&bytes).expect("read native source ODT");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    check_odt_drawing_extents(&bytes);
    check_saved_document("generated ODT import", &expected, &imported);
    assert_eq!(note_references(&imported), note_references(&expected));
    check_reexport(&expected, &imported);
}

#[test]
#[ignore = "requires WRITER_FIDELITY_ODT_COPY pointing to the generated fidelity sample saved by Writer as ODT"]
fn generated_writer_odt_preserves_placed_content() {
    let limits = PackageLimits::default();
    let bytes = support::generated_copy("WRITER_FIDELITY_ODT_COPY", limits.max_package_size);
    let imported = read_odt_bytes_with_limits(&bytes, limits).expect("import Writer Save As ODT");
    check_odt_drawing_extents(&bytes);
    let expected = writer_fidelity_sample();
    check_saved_document("Writer ODT import", &expected, &imported);
    assert_eq!(
        note_references(&imported)
            .iter()
            .map(|reference| reference.label.as_str())
            .collect::<Vec<_>>(),
        ["1", "i"],
        "Writer footnote and endnote citations"
    );
    check_reexport(&expected, &imported);
    check_writer_diagnostics(&imported, &[]);
}

#[test]
#[ignore = "requires WRITER_GENERATED_ODT_COPY pointing to the fresh generated broad sample saved by Writer as ODT"]
fn generated_writer_odt_preserves_contents_review_text_and_spacing() {
    let limits = PackageLimits::default();
    let bytes = support::generated_copy("WRITER_GENERATED_ODT_COPY", limits.max_package_size);
    let imported = read_odt_bytes_with_limits(&bytes, limits).expect("import Writer Save As ODT");
    let native = write_odt_bytes(&imported).expect("save the broad report as native ODT");
    let reopened = read_odt_bytes(&native).expect("reopen the broad report");
    assert!(reopened.warnings.is_empty(), "{:?}", reopened.warnings);
    let expected = compatibility_sample();
    for actual in [&imported, &reopened] {
        let body = &actual.sections[0].blocks;
        let Block::TableOfContents(contents) = &body[1] else {
            panic!("expected live contents");
        };
        assert_eq!(
            &body[1], &expected.sections[0].blocks[1],
            "live contents title, labels, levels and links"
        );
        for entry in &contents.entries {
            assert!(body
                .iter()
                .any(|block| matches!(block, Block::Heading(heading)
                if heading.bookmark_id.as_deref() == Some(entry.target_bookmark_id.as_str()))));
        }
        for index in [2, 4, 5] {
            let (Block::Paragraph(source), Block::Paragraph(saved)) =
                (&expected.sections[0].blocks[index], &body[index])
            else {
                panic!("expected paragraph at {index}");
            };
            assert_eq!(saved.inlines, source.inlines, "text styling at {index}");
            if index == 4 {
                let style = actual
                    .style(&saved.style)
                    .expect("centered paragraph style");
                assert_eq!(style.properties.paragraph.as_ref(), Some(&source.format));
            }
        }
        let Block::Table(table) = &body[7] else {
            panic!("expected survey table")
        };
        assert_eq!(table.column_widths, [250, 250, 500]);
        assert_eq!(actual.notes.len(), 1);
        assert_eq!(note_references(actual).len(), 1);
        let (Some(Block::Paragraph(source)), Some(Block::Paragraph(saved))) =
            (expected.sections[0].blocks.last(), body.last())
        else {
            panic!("expected review paragraph at the end of the broad sample");
        };
        assert_eq!(text(&saved.inlines), text(&source.inlines));
        assert_eq!(
            revision_runs(&saved.inlines),
            revision_runs(&source.inlines)
        );
    }
    check_writer_diagnostics(
        &imported,
        &[(
            "odt_unsupported_element",
            "Unsupported ODT element 'section-properties' was ignored during import",
        )],
    );
}

fn revision_runs(inlines: &[Inline]) -> Vec<(&str, TrackedChangeKind)> {
    inlines
        .iter()
        .filter_map(|inline| {
            inline
                .tracked_change
                .as_ref()
                .map(|change| (inline.text.as_str(), change.kind))
        })
        .collect()
}

fn check_writer_diagnostics(imported: &Document, additional: &[(&str, &str)]) {
    let mut warnings: Vec<_> = imported
        .warnings
        .iter()
        .map(|warning| (warning.code.as_str(), warning.message.as_str()))
        .collect();
    warnings.sort_unstable();
    let mut expected = Vec::from(WRITER_DECLARATION_WARNINGS);
    expected.extend_from_slice(additional);
    expected.sort_unstable();
    assert_eq!(warnings, expected, "Writer ODT import diagnostics");
}

fn check_reexport(expected: &Document, imported: &Document) {
    let odt = write_odt_bytes(imported).expect("save imported model as a native ODT copy");
    check_odt_drawing_extents(&odt);
    let reopened = read_odt_bytes(&odt).expect("reopen the native ODT copy");
    assert!(
        reopened.warnings.is_empty(),
        "native reopen: {:?}",
        reopened.warnings
    );
    check_saved_document("native ODT reopen", expected, &reopened);
    assert_eq!(
        note_references(&reopened),
        note_references(imported),
        "native Save As retains imported note identifiers and labels"
    );
    let docx = write_docx_bytes(&reopened).expect("export the reopened copy as DOCX");
    let exchanged = read_docx_bytes(&docx).expect("reimport the DOCX copy");
    assert!(
        exchanged.warnings.is_empty(),
        "DOCX reimport: {:?}",
        exchanged.warnings
    );
    check_saved_document("DOCX reimport", expected, &exchanged);
}

fn check_saved_document(stage: &str, expected: &Document, actual: &Document) {
    assert_eq!(actual.sections.len(), 1, "{stage}: one survey section");
    assert_eq!(actual.assets.len(), 2, "{stage}: two referenced images");
    assert_eq!(actual.notes.len(), 2, "{stage}: two referenced notes");
    let model = &expected.sections[0].blocks;
    let saved = &actual.sections[0].blocks;
    assert_eq!(
        saved.len(),
        model.len(),
        "{stage}: block count and attached captions"
    );
    for (index, (model, saved)) in model.iter().zip(saved).enumerate() {
        match (model, saved) {
            (Block::Heading(model), Block::Heading(saved)) => {
                assert_eq!(saved.level, model.level, "{stage}: heading level");
                assert_eq!(
                    text(&saved.inlines),
                    text(&model.inlines),
                    "{stage}: heading text"
                );
            }
            (Block::Paragraph(model), Block::Paragraph(saved)) => {
                assert_eq!(
                    paragraph_parts(actual, &saved.inlines),
                    paragraph_parts(expected, &model.inlines),
                    "{stage}: text and note positions at block {index}"
                );
            }
            (Block::Image(model), Block::Image(saved)) => {
                assert_eq!(
                    saved.presentation, model.presentation,
                    "{stage}: figure placement and attached caption at block {index}"
                );
                assert_eq!(
                    saved.alt_text, model.alt_text,
                    "{stage}: figure alternative text at block {index}"
                );
                let expected_asset = &expected.assets[&model.asset_id];
                let actual_asset = &actual.assets[&saved.asset_id];
                assert_eq!(
                    image_dimensions(actual_asset),
                    image_dimensions(expected_asset),
                    "{stage}: intrinsic figure proportions at block {index}"
                );
                assert!(
                    actual_asset.bytes == expected_asset.bytes,
                    "{stage}: figure payload changed at block {index}"
                );
            }
            (Block::Table(model), Block::Table(saved)) => {
                assert_eq!(
                    saved.column_widths,
                    [250, 250, 500],
                    "{stage}: fixed unequal table widths"
                );
                assert_eq!(
                    table_cells(saved),
                    table_cells(model),
                    "{stage}: table dimensions, text and cell order"
                );
            }
            _ => panic!("{stage}: block {index} changed kind or position"),
        }
    }
}

fn check_odt_drawing_extents(bytes: &[u8]) {
    let mut xml = String::new();
    ZipArchive::new(Cursor::new(bytes))
        .unwrap()
        .by_name("content.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    let frames: Vec<_> = xml
        .match_indices("<draw:frame ")
        .map(|(index, _)| xml[index..].split_once('>').unwrap().0)
        .collect();
    assert_eq!(frames.len(), 2, "two inline drawing areas");
    for (frame, (width, height)) in frames.into_iter().zip([(2.0, 1.125), (7.0 / 6.0, 1.75)]) {
        let actual_width = frame_inches(frame, "svg:width");
        let actual_height = frame_inches(frame, "svg:height");
        assert!(
            (actual_width - width).abs() <= 0.005 && (actual_height - height).abs() <= 0.005,
            "drawing extents {actual_width} × {actual_height} in; expected {width} × {height} in"
        );
    }
}

fn frame_inches(tag: &str, attribute: &str) -> f64 {
    let (_, value) = tag
        .split_once(&format!(" {attribute}=\""))
        .expect("drawing extent attribute");
    let (length, _) = value.split_once('"').expect("drawing extent value");
    for (unit, factor) in [("in", 1.0), ("cm", 2.54), ("mm", 25.4), ("pt", 72.0)] {
        if let Some(number) = length.strip_suffix(unit) {
            return number.parse::<f64>().expect("drawing length") / factor;
        }
    }
    panic!("expected a physical drawing extent, found {length}");
}

fn image_dimensions(asset: &AssetRef) -> (u32, u32) {
    assert_eq!(asset.media_type, "image/png");
    let png = png::Decoder::new(Cursor::new(&asset.bytes))
        .read_info()
        .expect("read survey PNG header");
    (png.info().width, png.info().height)
}

fn table_cells(table: &Table) -> Vec<Vec<String>> {
    table
        .rows
        .iter()
        .map(|row| {
            row.cells
                .iter()
                .map(|cell| {
                    let [Block::Paragraph(paragraph)] = cell.blocks.as_slice() else {
                        panic!("expected one paragraph in a survey table cell")
                    };
                    text(&paragraph.inlines)
                })
                .collect()
        })
        .collect()
}

fn text(inlines: &[Inline]) -> String {
    inlines.iter().map(|inline| inline.text.as_str()).collect()
}

#[derive(Debug, PartialEq, Eq)]
enum ParagraphPart<'a> {
    Text(String),
    Note(NoteKind, &'a str),
}

fn paragraph_parts<'a>(document: &'a Document, inlines: &[Inline]) -> Vec<ParagraphPart<'a>> {
    let mut parts = Vec::new();
    for inline in inlines {
        if let Some(reference) = &inline.note_reference {
            assert!(!reference.label.is_empty(), "visible note citation");
            let note = &document.notes[&reference.id];
            assert_eq!(
                note.kind, reference.kind,
                "note kind agrees with its anchor"
            );
            parts.push(ParagraphPart::Note(reference.kind, &note.body));
        } else if let Some(ParagraphPart::Text(text)) = parts.last_mut() {
            text.push_str(&inline.text);
        } else {
            parts.push(ParagraphPart::Text(inline.text.clone()));
        }
    }
    parts
}

fn note_references(document: &Document) -> Vec<&InlineNoteReference> {
    document.sections[0]
        .blocks
        .iter()
        .flat_map(|block| match block {
            Block::Paragraph(paragraph) => paragraph.inlines.as_slice(),
            _ => &[],
        })
        .filter_map(|inline| inline.note_reference.as_ref())
        .collect()
}
