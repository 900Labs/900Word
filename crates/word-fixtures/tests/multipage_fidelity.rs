use word_core::{Block, Document, PageField, PageRegion, PageRegionBlock, PageRegionKind};
use word_docx::{
    read_docx_bytes, read_docx_bytes_with_limits, write_docx_bytes, PackageLimits as DocxLimits,
};
use word_fixtures::multipage_sample;
use word_odf::{
    read_odt_bytes, read_odt_bytes_with_limits, write_odt_bytes, PackageLimits as OdtLimits,
};

mod support;

const WRITER_ODT_IMPORT_WARNINGS: [(&str, &str); 3] = [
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
fn multipage_sample_preserves_breaks_and_page_regions() {
    let expected = multipage_sample();
    let body = body_pages(&expected);
    assert_eq!(
        body.iter()
            .map(|page| page.split_once(':').unwrap().0)
            .collect::<Vec<_>>(),
        ["TIDELINE", "REEDBANK", "GRAVELBAR", "WATCHPOST"]
    );
    let odt = read_odt_bytes(&write_odt_bytes(&expected).expect("write generated ODT"))
        .expect("read generated ODT");
    let docx = read_docx_bytes(&write_docx_bytes(&expected).expect("write generated DOCX"))
        .expect("read generated DOCX");
    assert_roundtrip("generated ODT import", &expected, &odt, &[]);
    assert_roundtrip("generated DOCX import", &expected, &docx, &[]);
}

#[test]
#[ignore = "requires WRITER_MULTIPAGE_ODT_COPY pointing to the generated four-page sample saved by Writer as ODT"]
fn generated_writer_multipage_odt_preserves_breaks_and_page_regions() {
    let limits = OdtLimits::default();
    let bytes = support::generated_copy("WRITER_MULTIPAGE_ODT_COPY", limits.max_package_size);
    let imported = read_odt_bytes_with_limits(&bytes, limits).expect("import Writer ODT");
    assert_roundtrip(
        "Writer ODT import",
        &multipage_sample(),
        &imported,
        &WRITER_ODT_IMPORT_WARNINGS,
    );
}

#[test]
#[ignore = "requires WRITER_MULTIPAGE_DOCX_COPY pointing to the generated four-page sample saved by Writer as DOCX"]
fn generated_writer_multipage_docx_preserves_breaks_and_page_regions() {
    check_multipage_docx("WRITER_MULTIPAGE_DOCX_COPY", "Writer DOCX import");
}

#[test]
#[ignore = "requires WORD_MULTIPAGE_DOCX_COPY pointing to the generated four-page sample saved by Word as DOCX"]
fn generated_word_multipage_docx_preserves_breaks_and_page_regions() {
    check_multipage_docx("WORD_MULTIPAGE_DOCX_COPY", "Word DOCX import");
}

fn check_multipage_docx(variable: &str, stage: &str) {
    let limits = DocxLimits::default();
    let bytes = support::generated_copy(variable, limits.max_package_size);
    let imported = read_docx_bytes_with_limits(&bytes, limits).expect(stage);
    assert_roundtrip(stage, &multipage_sample(), &imported, &[]);
}

fn assert_roundtrip(
    stage: &str,
    expected: &Document,
    imported: &Document,
    expected_warnings: &[(&str, &str)],
) {
    assert_multipage_fidelity(stage, expected, imported, expected_warnings);
    let reopened = read_odt_bytes(&write_odt_bytes(imported).expect("write multipage ODT copy"))
        .expect("reopen multipage ODT copy");
    assert_multipage_fidelity("native ODT reopen", expected, &reopened, &[]);
    let exchanged =
        read_docx_bytes(&write_docx_bytes(&reopened).expect("write multipage DOCX export"))
            .expect("reimport multipage DOCX export");
    assert_multipage_fidelity("DOCX reimport", expected, &exchanged, &[]);
}

fn assert_multipage_fidelity(
    stage: &str,
    expected: &Document,
    actual: &Document,
    expected_warnings: &[(&str, &str)],
) {
    let mut warnings: Vec<_> = actual
        .warnings
        .iter()
        .map(|warning| (warning.code.as_str(), warning.message.as_str()))
        .collect();
    warnings.sort_unstable();
    assert_eq!(warnings, expected_warnings, "{stage}: diagnostics");
    assert_eq!(actual.sections.len(), 1, "{stage}: section count");
    assert_eq!(
        actual.sections[0].page, expected.sections[0].page,
        "{stage}: page setup"
    );
    assert_eq!(
        body_pages(actual),
        body_pages(expected),
        "{stage}: body text separated by three explicit breaks"
    );

    let expected = &expected.sections[0].page_regions;
    let actual = &actual.sections[0].page_regions;
    assert_eq!(
        actual.different_first_page, expected.different_first_page,
        "{stage}: first-page option"
    );
    assert_eq!(
        actual.different_even_pages, expected.different_even_pages,
        "{stage}: even-page option"
    );
    for kind in [
        PageRegionKind::FirstHeader,
        PageRegionKind::FirstFooter,
        PageRegionKind::EvenHeader,
        PageRegionKind::EvenFooter,
        PageRegionKind::Header,
        PageRegionKind::Footer,
    ] {
        let region = actual.region(kind);
        assert!(!region.read_only, "{stage}: {kind:?} is read-only");
        assert_eq!(
            region_parts(region),
            region_parts(expected.region(kind)),
            "{stage}: visible text and live fields in {kind:?}"
        );
    }
}

fn body_pages(document: &Document) -> Vec<String> {
    document.sections[0]
        .blocks
        .split(|block| matches!(block, Block::PageBreak))
        .map(|blocks| {
            let [Block::Paragraph(paragraph)] = blocks else {
                panic!("each sample page must contain one ordinary paragraph")
            };
            paragraph
                .inlines
                .iter()
                .map(|inline| inline.text.as_str())
                .collect()
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum RegionPart {
    Text(String),
    Field(PageField),
}

fn region_parts(region: &PageRegion) -> Vec<RegionPart> {
    let [PageRegionBlock::Paragraph(paragraph)] = region.blocks.as_slice() else {
        panic!("each sample page region must contain one paragraph")
    };
    let mut parts = Vec::new();
    for inline in &paragraph.inlines {
        if let Some(field) = inline.field {
            parts.push(RegionPart::Field(field));
        } else if let Some(RegionPart::Text(text)) = parts.last_mut() {
            text.push_str(&inline.text);
        } else {
            parts.push(RegionPart::Text(inline.text.clone()));
        }
    }
    parts
}
