use word_core::{
    Block, Document, DocumentCommand, DocumentError, Inline, InlineMark, NoteKind, Paragraph,
    StyleId, UndoStack,
};
use word_odf::{read_odt_bytes, write_odt_bytes};

fn paragraph(inlines: Vec<Inline>) -> Block {
    Block::Paragraph(Paragraph {
        bookmark_id: None,
        style: StyleId::from("body"),
        format: Default::default(),
        inlines,
    })
}

#[test]
fn split_annotations_survive_odt_save_reopen_and_one_undo() {
    let mut document = Document::new_untitled();
    let intro = Inline::text("Intro ");
    let mut claim = Inline::text("Claim");
    claim.comment_ids = vec!["cmt-audit".to_string()];
    claim.marks = vec![InlineMark::Bold];
    document.sections[0].blocks[0] = paragraph(vec![intro.clone(), claim.clone()]);
    document
        .apply_commands(vec![
            DocumentCommand::AddComment {
                id: "cmt-audit".to_string(),
                author: Some("Editor".to_string()),
                body: "Verify the claim & citation.".to_string(),
            },
            DocumentCommand::SetCommentResolved {
                id: "cmt-audit".to_string(),
                resolved: true,
            },
            DocumentCommand::InsertNote {
                section_index: 0,
                block_index: 0,
                inline_index: 2,
                id: "note-audit".to_string(),
                kind: NoteKind::Footnote,
                body: "Source <A> and page 4.".to_string(),
                label: Some("1".to_string()),
            },
        ])
        .expect("the fixture should have a comment and footnote");
    let original = document.clone();
    let Block::Paragraph(original_paragraph) = &original.sections[0].blocks[0] else {
        panic!("the fixture should have one paragraph");
    };
    let citation = original_paragraph.inlines[2].clone();

    let mut history = UndoStack::default();
    assert!(history
        .apply_commands(
            &mut document,
            vec![
                DocumentCommand::ReplaceBlock {
                    section_index: 0,
                    block_index: 0,
                    block: paragraph(vec![intro.clone()]),
                },
                DocumentCommand::InsertBlock {
                    section_index: 0,
                    block_index: 1,
                    block: paragraph(vec![claim.clone(), citation.clone()]),
                },
            ],
        )
        .expect("the split should commit"));
    assert_eq!(document.comments, original.comments);
    assert_eq!(document.notes, original.notes);

    let archive = write_odt_bytes(&document).expect("the split document should save as ODT");
    let reopened = read_odt_bytes(&archive).expect("the saved ODT should reopen");
    assert_eq!(reopened.sections[0].blocks, document.sections[0].blocks);
    let comment = &reopened.comments["cmt-audit"];
    assert_eq!(comment.id, "cmt-audit");
    assert_eq!(comment.author, "Editor");
    assert_eq!(
        comment.created_at,
        original.comments["cmt-audit"].created_at
    );
    assert_eq!(comment.body, "Verify the claim & citation.");
    assert!(comment.resolved);
    let note = &reopened.notes["note-audit"];
    assert_eq!(note.id, "note-audit");
    assert_eq!(note.kind, NoteKind::Footnote);
    assert_eq!(note.body, "Source <A> and page 4.");

    history
        .undo(&mut document)
        .expect("one undo should restore the original paragraph and annotations");
    assert_eq!(document, original);
    assert_eq!(
        history.undo(&mut document),
        Err(DocumentError::NothingToUndo)
    );
}
