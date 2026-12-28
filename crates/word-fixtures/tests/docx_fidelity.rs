use std::io::{self, Cursor, Read, Write};
use word_core::{
    Block, Document, DocumentCommand, Heading, Inline, PageField, PageRegionBlock, Table,
    TableCellPresentation,
};
use word_docx::{read_docx_bytes, read_docx_bytes_with_limits, write_docx_bytes, PackageLimits};
use word_fixtures::{compatibility_sample, SAMPLE_PNG};
use word_odf::{read_odt_bytes, write_odt_bytes};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

const GENERATED_STYLE_RENAMES: [(&str, &str); 5] = [
    ("Word900TocTitle", "900WordTOCtitle"),
    ("Word900TocEntry1", "900WordTOCentry1"),
    ("Word900TocEntry2", "900WordTOCentry2"),
    ("Word900TocEntry3", "900WordTOCentry3"),
    ("Word900ImageCaption", "900Wordimagecaption"),
];

#[test]
fn word_like_save_as_preserves_structural_fidelity() {
    let source = write_docx_bytes(&compatibility_sample()).expect("generated DOCX");
    let rewritten = rewrite_like_word_save_as(&source);
    // The old table was already remeasured by Word. Import the dimensions actually present.
    assert_roundtrip(&rewritten, &[129, 237, 634], None);
}

#[test]
fn long_linked_contents_survive_word_and_native_saves() {
    let mut document = Document::new_untitled();
    document.sections[0].blocks = (0..100)
        .map(|index| {
            Block::Heading(Heading {
                bookmark_id: Some(format!("section-{index}")),
                level: 1 + (index % 3) as u8,
                inlines: vec![Inline::text(format!("章 {index} {}", "å".repeat(130)))],
            })
        })
        .collect();
    document
        .apply_command(DocumentCommand::InsertOrUpdateTableOfContents {
            section_index: 0,
            block_index: 0,
        })
        .unwrap();
    assert!(
        matches!(&document.sections[0].blocks[0], Block::TableOfContents(toc) if toc.entries.len() == 100)
    );
    let imported = read_docx_bytes(&write_docx_bytes(&document).unwrap()).unwrap();
    let reopened = read_odt_bytes(&write_odt_bytes(&imported).unwrap()).unwrap();
    let exported = read_docx_bytes(&write_docx_bytes(&reopened).unwrap()).unwrap();
    for stage in [&imported, &reopened, &exported] {
        assert!(stage.warnings.is_empty(), "{:?}", stage.warnings);
        assert_eq!(stage.sections[0].blocks, document.sections[0].blocks);
    }
}

#[test]
#[ignore = "requires WORD_GENERATED_DOCX_COPY pointing to a fresh generated sample saved by Word"]
fn generated_word_save_as_preserves_structural_fidelity() {
    let bytes = generated_copy("WORD_GENERATED_DOCX_COPY");
    assert_roundtrip(&bytes, &[250, 250, 500], None);
}

#[test]
#[ignore = "requires WRITER_GENERATED_DOCX_COPY and the date displayed in WRITER_CACHED_DATE"]
fn generated_writer_save_as_preserves_structural_fidelity() {
    let bytes = generated_copy("WRITER_GENERATED_DOCX_COPY");
    let date = std::env::var("WRITER_CACHED_DATE").expect("supply the date displayed by Writer");
    assert!(!date.trim().is_empty());
    assert_roundtrip(&bytes, &[250, 250, 500], Some(&date));
}

fn generated_copy(variable: &str) -> Vec<u8> {
    let path = std::env::var_os(variable)
        .unwrap_or_else(|| panic!("set {variable} to the generated Save As output"));
    let limits = PackageLimits::default();
    let metadata = std::fs::metadata(&path).expect("read document metadata");
    assert!(metadata.is_file(), "the generated copy must be a file");
    assert!(
        metadata.len() <= limits.max_package_size,
        "DOCX exceeds package limit"
    );
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .expect("open the generated copy")
        .take(limits.max_package_size + 1)
        .read_to_end(&mut bytes)
        .expect("read the generated copy");
    assert!(
        bytes.len() as u64 <= limits.max_package_size,
        "DOCX exceeds package limit"
    );
    bytes
}

fn assert_roundtrip(bytes: &[u8], expected_widths: &[u16], cached_date: Option<&str>) {
    let original = compatibility_sample();
    let imported =
        read_docx_bytes_with_limits(bytes, PackageLimits::default()).expect("import DOCX");
    assert_fidelity(
        "DOCX import",
        &original,
        &imported,
        expected_widths,
        cached_date,
    );
    let mut codes: Vec<_> = imported.warnings.iter().map(|w| w.code.as_str()).collect();
    codes.sort_unstable();
    if cached_date.is_some() {
        assert_eq!(
            codes,
            ["docx_even_page_regions_ignored", "docx_field_degraded"]
        );
    } else {
        assert!(codes.is_empty(), "unexpected DOCX diagnostics: {codes:?}");
    }

    let odt = write_odt_bytes(&imported).expect("write ODT");
    let reopened = read_odt_bytes(&odt).expect("reopen ODT");
    assert_fidelity(
        "ODT reopen",
        &original,
        &reopened,
        expected_widths,
        cached_date,
    );
    assert!(
        reopened.warnings.is_empty(),
        "ODT diagnostics: {:?}",
        reopened.warnings
    );

    let docx = write_docx_bytes(&reopened).expect("write DOCX from reopened ODT");
    let mut archive = ZipArchive::new(Cursor::new(&docx)).expect("exported DOCX archive");
    let mut document_xml = String::new();
    archive
        .by_name("word/document.xml")
        .expect("exported document part")
        .read_to_string(&mut document_xml)
        .expect("read exported document part");
    let table_layout = document_xml
        .split_once("<w:tblLayout")
        .and_then(|(_, remainder)| remainder.split_once('>'));
    assert!(
        table_layout.is_some_and(|(attributes, _)| attributes.contains(r#"w:type="fixed""#)),
        "explicit table widths require fixed layout"
    );
    let reimported = read_docx_bytes(&docx).expect("reimport exported DOCX");
    assert_fidelity(
        "DOCX reimport",
        &original,
        &reimported,
        expected_widths,
        cached_date,
    );
    assert!(
        reimported.warnings.is_empty(),
        "re-export diagnostics: {:?}",
        reimported.warnings
    );
}

fn assert_fidelity(
    stage: &str,
    expected: &Document,
    actual: &Document,
    expected_widths: &[u16],
    cached_date: Option<&str>,
) {
    let expected_section = &expected.sections[0];
    let actual_section = &actual.sections[0];
    assert_eq!(actual.comments.len(), 1, "{stage}: comment count");
    let comment = actual.comments.values().next().unwrap();
    assert_eq!(
        comment.body, expected.comments["cmt-compat-1"].body,
        "{stage}: comment body"
    );
    assert!(
        actual_section
            .blocks
            .iter()
            .any(|block| matches!(block, Block::Paragraph(p)
        if p.inlines.iter().any(|i| i.comment_ids.contains(&comment.id)
            && i.text == "This sentence has a generated comment."))),
        "{stage}: comment anchor"
    );
    let expected_contents = expected_section
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::TableOfContents(contents) => Some(contents),
            _ => None,
        })
        .expect("generated contents");
    let actual_contents = actual_section
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::TableOfContents(contents) => Some(contents),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{stage}: missing structured contents"));
    assert_eq!(
        actual_contents, expected_contents,
        "{stage}: contents title, levels and links"
    );
    for entry in &actual_contents.entries {
        assert!(
            actual_section
                .blocks
                .iter()
                .any(|block| matches!(block, Block::Heading(heading)
                    if heading.bookmark_id.as_deref() == Some(&entry.target_bookmark_id)
                        && inline_text(&heading.inlines) == entry.text)),
            "{stage}: TOC entry lacks its heading bookmark or text"
        );
    }

    let expected_image = expected_section
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Image(image) => Some(image),
            _ => None,
        })
        .expect("generated image");
    let actual_image = actual_section
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Image(image) => Some(image),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{stage}: missing image"));
    assert_eq!(
        actual_image.presentation, expected_image.presentation,
        "{stage}: image alignment, scale and attached caption"
    );
    assert_eq!(
        actual_image.alt_text, expected_image.alt_text,
        "{stage}: image alternative text"
    );
    assert_eq!(
        actual.assets[&actual_image.asset_id].bytes, SAMPLE_PNG,
        "{stage}: image payload"
    );
    assert!(!actual_section.blocks.iter().any(|block| matches!(block, Block::Paragraph(paragraph)
        if Some(inline_text(&paragraph.inlines).as_str()) == actual_image.presentation.caption.as_deref())),
        "{stage}: image caption was also emitted as a body paragraph");

    let expected_table = sample_table(expected);
    let actual_table = sample_table(actual);
    assert_eq!(
        actual_table.column_widths, expected_widths,
        "{stage}: table column proportions"
    );
    assert_eq!(
        table_cells(actual_table),
        table_cells(expected_table),
        "{stage}: table cell text, dimensions, order and presentation"
    );

    let [PageRegionBlock::Paragraph(footer)] = actual_section.page_regions.footer.blocks.as_slice()
    else {
        panic!("{stage}: missing the footer paragraph")
    };
    let parts: Vec<_> = footer
        .inlines
        .iter()
        .map(|inline| {
            (
                inline.field,
                if inline.field.is_none() {
                    inline.text.as_str()
                } else {
                    ""
                },
            )
        })
        .collect();
    let mut expected = vec![
        (None, "Page "),
        (Some(PageField::PageNumber), ""),
        (None, " of "),
        (Some(PageField::PageCount), ""),
    ];
    let suffix;
    if let Some(date) = cached_date {
        suffix = format!(" - {date}");
        expected.push((None, &suffix));
    } else {
        expected.push((None, " - "));
        expected.push((Some(PageField::Date), ""));
    }
    assert_eq!(parts, expected, "{stage}: footer fields and text");
}

fn sample_table(document: &Document) -> &Table {
    document.sections[0]
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Table(table) => Some(table),
            _ => None,
        })
        .expect("the generated table survives")
}

fn table_cells(table: &Table) -> Vec<Vec<(&TableCellPresentation, String)>> {
    table
        .rows
        .iter()
        .map(|row| {
            row.cells
                .iter()
                .map(|cell| {
                    let [Block::Paragraph(paragraph)] = cell.blocks.as_slice() else {
                        panic!("expected one paragraph in a compatibility sample cell")
                    };
                    (&cell.presentation, inline_text(&paragraph.inlines))
                })
                .collect()
        })
        .collect()
}

fn inline_text(inlines: &[Inline]) -> String {
    inlines.iter().map(|inline| inline.text.as_str()).collect()
}

fn rewrite_like_word_save_as(bytes: &[u8]) -> Vec<u8> {
    let mut source = ZipArchive::new(Cursor::new(bytes)).expect("generated DOCX archive");
    let mut output = ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..source.len() {
        let mut entry = source.by_index(index).expect("generated ZIP entry");
        let name = entry.name().expect("generated part name").into_owned();
        output
            .start_file(&name, SimpleFileOptions::default())
            .expect("start rewritten part");
        match name.as_str() {
            "word/document.xml" | "word/styles.xml" | "word/footer1.xml" => {
                let mut xml = String::new();
                entry.read_to_string(&mut xml).expect("read generated XML");
                let updated = match name.as_str() {
                    "word/document.xml" => word_like_body(xml),
                    "word/styles.xml" => rename_generated_styles(xml),
                    _ => substitute_elements(
                        &xml,
                        r#"<w:fldSimple w:instr=" PAGE ">"#,
                        "</w:fldSimple>",
                        concat!(
                            r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>"#,
                            r#"<w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r>"#,
                            r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r>"#,
                            "<w:r><w:t>37</w:t></w:r>",
                            r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#,
                        ),
                    ),
                };
                output
                    .write_all(updated.as_bytes())
                    .expect("write synthetic XML");
            }
            _ => {
                io::copy(&mut entry, &mut output).expect("copy generated part");
            }
        }
    }
    output
        .finish()
        .expect("finish generated Word-like ZIP")
        .into_inner()
}

fn rename_generated_styles(mut xml: String) -> String {
    for (source, observed) in GENERATED_STYLE_RENAMES {
        xml = xml.replace(source, observed);
    }
    xml
}

fn word_like_body(xml: String) -> String {
    let xml = rename_generated_styles(xml);
    assert!(
        xml.contains(r#"w:val="900WordTOCtitle""#)
            && xml.contains(r#"w:val="900Wordimagecaption""#),
        "the generated contents and caption must use the observed Word style identifiers"
    );
    assert!(xml.contains("<w:r><w:drawing>"), "generated drawing run");
    let xml = xml.replace(
        "<w:r><w:drawing>",
        "<w:r><w:rPr><w:noProof/></w:rPr><w:drawing>",
    );
    let xml = substitute_elements(
        &xml,
        "<w:tblPr>",
        "</w:tblPr>",
        r#"<w:tblPr><w:tblW w:w="0" w:type="auto"/><w:tblInd w:w="10" w:type="dxa"/></w:tblPr>"#,
    );
    let xml = substitute_elements(
        &xml,
        "<w:tblGrid>",
        "</w:tblGrid>",
        r#"<w:tblGrid><w:gridCol w:w="656"/><w:gridCol w:w="1199"/><w:gridCol w:w="3217"/></w:tblGrid>"#,
    );
    substitute_elements(&xml, "<w:tcW ", "/>", r#"<w:tcW w:w="0" w:type="auto"/>"#)
}

// Operate only on the synthetic output of our own writer, so a missing fixture marker fails fast.
fn substitute_elements(xml: &str, opening: &str, closing: &str, replacement: &str) -> String {
    assert!(xml.contains(opening), "missing generated marker {opening}");
    let mut rewritten = String::new();
    let mut rest = xml;
    while let Some((before, element)) = rest.split_once(opening) {
        rewritten.push_str(before);
        rewritten.push_str(replacement);
        (_, rest) = element
            .split_once(closing)
            .expect("generated closing marker");
    }
    rewritten.push_str(rest);
    rewritten
}
