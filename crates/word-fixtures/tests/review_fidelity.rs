use word_core::{
    Block, Document, DocumentCommand, Inline, InlineMark, TableOfContents,
    TableOfContentsEntryEdit, TrackedChange, TrackedChangeKind,
};
use word_docx::{read_docx_bytes, write_docx_bytes};
use word_fixtures::{curated_review_sample, review_fidelity_sample};
use word_odf::{read_odt_bytes, read_odt_bytes_with_limits, write_odt_bytes, PackageLimits};

mod support;

const TOC_INDEX: usize = 0;
const ACCESS_HEADING: usize = 1;
const SURVEY_HEADING: usize = 3;
const REVIEW_PARAGRAPH: usize = 4;
const REPORT_HEADING: usize = 5;
const OUTLINE_TARGETS: &[usize] = &[ACCESS_HEADING, SURVEY_HEADING, REPORT_HEADING];
const CURATED_TARGETS: &[usize] = &[REPORT_HEADING, ACCESS_HEADING];

#[test]
fn native_review_odt_retains_editable_contents_and_grouped_revisions() {
    let source = review_fidelity_sample();
    let reopened = save_and_reopen(&source);
    assert_eq!(review_changes(&reopened), review_changes(&source));
    check_review_roundtrip(&source, &reopened);
}

#[test]
#[ignore = "requires WRITER_REVIEW_ODT_COPY pointing to the generated review sample saved by Writer as ODT"]
fn generated_writer_odt_retains_editable_contents_and_grouped_revisions() {
    let imported = read_writer_copy("WRITER_REVIEW_ODT_COPY");
    check_review_roundtrip(&review_fidelity_sample(), &imported);
}

#[test]
fn native_review_odt_retains_curated_contents() {
    let source = curated_review_sample();
    check_curated_roundtrip(&source, &source);
}

#[test]
#[ignore = "requires WRITER_CURATED_ODT_COPY pointing to the generated curated sample saved by Writer as ODT"]
fn generated_writer_odt_retains_curated_contents() {
    let imported = read_writer_copy("WRITER_CURATED_ODT_COPY");
    check_curated_roundtrip(&curated_review_sample(), &imported);
}

#[test]
#[ignore = "requires WRITER_UPDATED_ODT_COPY and WRITER_UPDATED_CURATED_ODT_COPY after Writer Update Index"]
fn writer_update_index_rebuilds_both_outlines_and_keeps_review_edits() {
    // Save As alone leaves the old cached row (or the curated subset) intact.
    // Recalculation adds the renamed heading, even when it was previously omitted.
    for (variable, mut expected) in [
        ("WRITER_UPDATED_ODT_COPY", review_fidelity_sample()),
        ("WRITER_UPDATED_CURATED_ODT_COPY", curated_review_sample()),
    ] {
        let Block::Heading(heading) = &mut expected.sections[0].blocks[SURVEY_HEADING] else {
            panic!("missing survey heading");
        };
        heading.inlines = vec![Inline::text("Survey window for June")];
        expected
            .apply_command(DocumentCommand::InsertOrUpdateTableOfContents {
                section_index: 0,
                block_index: TOC_INDEX,
            })
            .expect("regenerate the expected rows from the new outline");

        let imported = read_writer_copy(variable);
        assert_eq!(toc(&imported).title, toc(&expected).title);
        assert_eq!(toc(&imported).entries[1].text, "Survey window for June");
        for &index in OUTLINE_TARGETS {
            let Block::Heading(heading) = &imported.sections[0].blocks[index] else {
                panic!("refreshed row lost its heading");
            };
            let Block::Heading(original) = &expected.sections[0].blocks[index] else {
                unreachable!()
            };
            assert_eq!(heading.bookmark_id, original.bookmark_id);
        }
        check_review_roundtrip(&expected, &imported);
    }
}

fn read_writer_copy(variable: &str) -> Document {
    let limits = PackageLimits::default();
    let bytes = support::generated_copy(variable, limits.max_package_size);
    let imported = read_odt_bytes_with_limits(&bytes, limits).expect("import Writer Save As ODT");

    let mut warnings: Vec<_> = imported
        .warnings
        .iter()
        .map(|warning| (warning.code.as_str(), warning.message.as_str()))
        .collect();
    warnings.sort_unstable();
    assert_eq!(
        warnings,
        [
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
                "Unsupported ODT element 'section-properties' was ignored during import",
            ),
            (
                "odt_unsupported_element",
                "Unsupported ODT element 'sequence-decls' was ignored during import",
            ),
        ],
        "Writer Save As diagnostics"
    );
    imported
}

fn check_review_roundtrip(source: &Document, imported: &Document) {
    let reopened = check_native_review_roundtrip(source, imported, OUTLINE_TARGETS);
    let docx = write_docx_bytes(&reopened).expect("export editable review copy as DOCX");
    let mut exchanged = read_docx_bytes(&docx).expect("reopen the DOCX review copy");
    assert_no_warnings(&exchanged);
    assert_pending_report(source, &exchanged, OUTLINE_TARGETS);
    exchanged
        .apply_command(DocumentCommand::AcceptAllTrackedChanges)
        .expect("accept the DOCX review copy");
    assert_review_text(&exchanged, "Tuesday morning", OUTLINE_TARGETS);
}

fn check_curated_roundtrip(source: &Document, imported: &Document) {
    let reopened = check_native_review_roundtrip(source, imported, CURATED_TARGETS);
    let contents = toc(&reopened);
    assert_eq!(contents.title, "Field crew quick reference");
    assert_eq!(
        contents
            .entries
            .iter()
            .map(|entry| (entry.level, entry.text.as_str()))
            .collect::<Vec<_>>(),
        [(1, "Where to leave the key"), (3, "Site access")]
    );
}

fn check_native_review_roundtrip(
    source: &Document,
    imported: &Document,
    targets: &[usize],
) -> Document {
    assert_pending_report(source, imported, targets);
    assert!(
        imported.track_changes.recording,
        "recording remains enabled"
    );
    let reopened = save_and_reopen(imported);
    assert_pending_report(source, &reopened, targets);
    assert_eq!(review_changes(&reopened), review_changes(imported));
    assert!(reopened.track_changes.recording);

    check_contents_edits(reopened.clone());
    check_revision_edits(&reopened, targets);
    reopened
}

fn assert_pending_report(source: &Document, actual: &Document, targets: &[usize]) {
    assert_eq!(actual.sections.len(), 1);
    let expected_blocks = &source.sections[0].blocks;
    let actual_blocks = &actual.sections[0].blocks;
    assert_eq!(actual_blocks.len(), expected_blocks.len());
    assert_eq!(toc(actual), toc(source));
    assert_contents_targets(actual, targets);
    for (expected, saved) in expected_blocks[1..].iter().zip(&actual_blocks[1..]) {
        match (expected, saved) {
            (Block::Heading(expected), Block::Heading(saved)) => {
                assert_eq!(saved.level, expected.level);
                assert_eq!(text(&saved.inlines), text(&expected.inlines));
            }
            (Block::Paragraph(expected), Block::Paragraph(saved)) => {
                assert_eq!(text(&saved.inlines), text(&expected.inlines));
            }
            _ => panic!("report block changed kind or position"),
        }
    }
    let actual = review_inlines(actual);
    let expected = review_inlines(source);
    for (saved, expected) in actual.iter().zip(expected) {
        assert_eq!(
            saved.text, expected.text,
            "revision and unchanged text order"
        );
        assert_eq!(saved.marks, expected.marks, "revision formatting");
        let revision =
            |change: &TrackedChange| (change.kind, change.author.clone(), change.created_at);
        assert_eq!(
            saved.tracked_change.as_ref().map(revision),
            expected.tracked_change.as_ref().map(revision),
            "review metadata for {:?}",
            saved.text
        );
    }
    assert_eq!(actual.len(), expected.len());
}

fn check_contents_edits(mut document: Document) {
    let edited_title = "Maintenance guide";
    document
        .apply_command(DocumentCommand::UpdateTableOfContents {
            section_index: 0,
            block_index: TOC_INDEX,
            title: edited_title.to_string(),
            entries: vec![
                TableOfContentsEntryEdit {
                    text: "Where to leave the key".to_string(),
                    level: 1,
                    target_block_index: REPORT_HEADING,
                },
                TableOfContentsEntryEdit {
                    text: "Site access".to_string(),
                    level: 1,
                    target_block_index: ACCESS_HEADING,
                },
            ],
        })
        .expect("edit title and selected contents entries");
    let mut reopened = save_and_reopen(&document);
    assert_eq!(toc(&reopened), toc(&document));
    assert_eq!(toc(&reopened).title, edited_title);
    assert_eq!(toc(&reopened).entries[0].text, "Where to leave the key");
    assert_eq!(toc(&reopened).entries[1].text, "Site access");
    assert_contents_targets(&reopened, CURATED_TARGETS);

    let new_heading_text = "Inspection schedule";
    let mut heading = reopened.sections[0].blocks[SURVEY_HEADING].clone();
    let Block::Heading(heading_model) = &mut heading else {
        panic!("expected a heading to update");
    };
    heading_model.inlines = vec![Inline::text(new_heading_text)];
    reopened
        .apply_commands(vec![
            DocumentCommand::ReplaceBlock {
                section_index: 0,
                block_index: SURVEY_HEADING,
                block: heading,
            },
            DocumentCommand::InsertOrUpdateTableOfContents {
                section_index: 0,
                block_index: TOC_INDEX,
            },
        ])
        .expect("rename a linked heading and refresh contents");
    let mut refreshed = save_and_reopen(&reopened);
    assert_eq!(toc(&refreshed).title, edited_title);
    assert_eq!(
        toc(&refreshed)
            .entries
            .iter()
            .map(|entry| (entry.level, entry.text.as_str()))
            .collect::<Vec<_>>(),
        [
            (1, "Access and staging"),
            (2, new_heading_text),
            (1, "Reporting and handover")
        ]
    );
    assert_contents_targets(&refreshed, OUTLINE_TARGETS);
    assert_eq!(review_changes(&refreshed), review_changes(&document));

    refreshed
        .apply_command(DocumentCommand::RemoveTableOfContents {
            section_index: 0,
            block_index: TOC_INDEX,
        })
        .expect("remove the edited contents");
    let removed = save_and_reopen(&refreshed);
    let blocks = &removed.sections[0].blocks;
    assert_eq!(blocks.len(), document.sections[0].blocks.len() - 1);
    assert!(!blocks
        .iter()
        .any(|block| matches!(block, Block::TableOfContents(_))));
    assert_eq!(
        blocks[SURVEY_HEADING - 1],
        refreshed.sections[0].blocks[SURVEY_HEADING - 1]
    );
}

fn check_revision_edits(document: &Document, targets: &[usize]) {
    let insertion = change_id(document, TrackedChangeKind::Insertion);
    let deletion = change_id(document, TrackedChangeKind::Deletion);
    assert_ne!(insertion, deletion);

    let mut accepted = document.clone();
    accepted
        .apply_command(DocumentCommand::AcceptTrackedChange {
            id: insertion.clone(),
        })
        .expect("accept both formatting runs of the inserted text");
    assert_eq!(review_changes(&accepted).len(), 1);
    accepted
        .apply_command(DocumentCommand::AcceptTrackedChange {
            id: deletion.clone(),
        })
        .expect("remove the pending deletion");
    let accepted = save_and_reopen(&accepted);
    assert_review_text(&accepted, "Tuesday morning", targets);
    assert!(review_inlines(&accepted)
        .iter()
        .any(|inline| inline.text == "Tuesday" && inline.marks.contains(&InlineMark::Bold)));

    let mut rejected = document.clone();
    rejected
        .apply_command(DocumentCommand::RejectTrackedChange { id: deletion })
        .expect("restore the originally deleted text");
    assert_eq!(review_changes(&rejected).len(), 2);
    rejected
        .apply_command(DocumentCommand::RejectTrackedChange { id: insertion })
        .expect("remove both formatting runs of the pending insertion");
    assert_review_text(&save_and_reopen(&rejected), "Monday afternoon", targets);
}

fn assert_review_text(document: &Document, window: &str, targets: &[usize]) {
    assert!(review_changes(document).is_empty());
    assert_eq!(
        text(review_inlines(document)),
        format!("Inspect the culvert on {window}. Meet at the west gate.")
    );
    assert_contents_targets(document, targets);
}

fn change_id(document: &Document, kind: TrackedChangeKind) -> String {
    let changes = review_changes(document);
    let mut matching = changes.iter().filter(|change| change.kind == kind);
    let first = matching.next().expect("editable pending revision");
    assert!(!first.id.is_empty());
    assert!(
        matching.all(|change| change.id == first.id),
        "one ID for a contiguous change"
    );
    first.id.clone()
}

fn assert_contents_targets(document: &Document, indices: &[usize]) {
    let entries = &toc(document).entries;
    assert_eq!(entries.len(), indices.len());
    for (entry, &index) in entries.iter().zip(indices) {
        let Block::Heading(heading) = &document.sections[0].blocks[index] else {
            panic!("contents target is not a heading");
        };
        assert_eq!(
            heading.bookmark_id.as_deref(),
            Some(entry.target_bookmark_id.as_str())
        );
    }
}

fn toc(document: &Document) -> &TableOfContents {
    let blocks = &document.sections[0].blocks;
    assert_eq!(
        blocks
            .iter()
            .filter(|block| matches!(block, Block::TableOfContents(_)))
            .count(),
        1
    );
    let Block::TableOfContents(toc) = &blocks[TOC_INDEX] else {
        panic!("expected live contents in the report");
    };
    toc
}

fn review_inlines(document: &Document) -> &[Inline] {
    let Block::Paragraph(paragraph) = &document.sections[0].blocks[REVIEW_PARAGRAPH] else {
        panic!("expected survey window paragraph");
    };
    &paragraph.inlines
}

fn review_changes(document: &Document) -> Vec<&TrackedChange> {
    review_inlines(document)
        .iter()
        .filter_map(|inline| inline.tracked_change.as_ref())
        .collect()
}

fn text(inlines: &[Inline]) -> String {
    inlines.iter().map(|inline| inline.text.as_str()).collect()
}

fn save_and_reopen(document: &Document) -> Document {
    let bytes = write_odt_bytes(document).expect("write native review ODT copy");
    let reopened = read_odt_bytes(&bytes).expect("reopen native review ODT copy");
    assert_no_warnings(&reopened);
    reopened
}

fn assert_no_warnings(document: &Document) {
    assert!(document.warnings.is_empty(), "{:?}", document.warnings);
}
