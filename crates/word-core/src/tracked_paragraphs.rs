use std::collections::{BTreeMap, BTreeSet};

use super::{
    Block, DocumentError, Inline, ParagraphBreakSide, Section, TrackedChange, TrackedChangeKind,
    TrackedChangeResolution, MAX_BLOCK_DEPTH,
};

struct RevisionIdentity<'a> {
    first: &'a TrackedChange,
    has_break: bool,
    has_deletion: bool,
    mismatched: bool,
}

/// Validate every chosen break before resolving any text in its revision.
pub(super) fn plan_joins(
    sections: &[Section],
    id: Option<&str>,
    resolution: TrackedChangeResolution,
) -> Result<Vec<Vec<usize>>, DocumentError> {
    if !sections
        .iter()
        .any(|section| has_boundary(&section.blocks, 0))
    {
        return Ok(vec![Vec::new(); sections.len()]);
    }
    let mut identities = BTreeMap::new();
    let mut pairs = BTreeSet::new();
    let mut joins = Vec::with_capacity(sections.len());
    for section in sections {
        let mut section_joins = Vec::new();
        for (index, block) in section.blocks.iter().enumerate() {
            inspect_identities(block, id, 0, &mut identities)?;
            let Block::Paragraph(paragraph) = block else {
                continue;
            };
            for (position, inline) in paragraph.inlines.iter().enumerate() {
                let Some(change) = inline.tracked_change.as_ref() else {
                    continue;
                };
                let TrackedChangeKind::ParagraphBreak { ordinal, side } = change.kind else {
                    continue;
                };
                if id.is_some_and(|id| id != change.id) {
                    continue;
                }
                if inline.paragraph_break_change().is_none() {
                    return Err(invalid("the break marker carries visible content"));
                }
                let right_index = match side {
                    ParagraphBreakSide::Before if position == 0 => index,
                    ParagraphBreakSide::After if position + 1 == paragraph.inlines.len() => {
                        index + 1
                    }
                    _ => return Err(invalid("the marker moved away from its paragraph edge")),
                };
                validate_pair(&section.blocks, right_index, resolution)?;
                if side == ParagraphBreakSide::Before {
                    if !pairs.insert((change.id.as_str(), ordinal)) {
                        return Err(invalid("a break marker was duplicated"));
                    }
                    if resolution == TrackedChangeResolution::Reject {
                        section_joins.push(right_index);
                    }
                }
            }
        }
        joins.push(section_joins);
    }
    if identities
        .values()
        .any(|identity| identity.has_break && (identity.mismatched || identity.has_deletion))
    {
        return Err(invalid("the revision ID refers to conflicting changes"));
    }
    Ok(joins)
}

pub(super) fn has_boundary_inline(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| {
        inline
            .tracked_change
            .as_ref()
            .is_some_and(|change| matches!(change.kind, TrackedChangeKind::ParagraphBreak { .. }))
    })
}

fn has_boundary(blocks: &[Block], depth: usize) -> bool {
    depth <= MAX_BLOCK_DEPTH
        && blocks.iter().any(|block| match block {
            Block::Paragraph(paragraph) => has_boundary_inline(&paragraph.inlines),
            Block::Heading(heading) => has_boundary_inline(&heading.inlines),
            Block::List(list) => list
                .items
                .iter()
                .any(|item| has_boundary(&item.blocks, depth + 1)),
            Block::Table(table) => table
                .rows
                .iter()
                .flat_map(|row| &row.cells)
                .any(|cell| has_boundary(&cell.blocks, depth + 1)),
            Block::TableOfContents(_) | Block::Image(_) | Block::PageBreak => false,
        })
}

fn inspect_identities<'a>(
    block: &'a Block,
    id: Option<&str>,
    depth: usize,
    identities: &mut BTreeMap<&'a str, RevisionIdentity<'a>>,
) -> Result<(), DocumentError> {
    if depth > MAX_BLOCK_DEPTH {
        return Ok(());
    }
    let inlines = match block {
        Block::Paragraph(paragraph) => &paragraph.inlines,
        Block::Heading(heading) => &heading.inlines,
        Block::List(list) => {
            for block in list.items.iter().flat_map(|item| &item.blocks) {
                inspect_identities(block, id, depth + 1, identities)?;
            }
            return Ok(());
        }
        Block::Table(table) => {
            for block in table
                .rows
                .iter()
                .flat_map(|row| &row.cells)
                .flat_map(|cell| &cell.blocks)
            {
                inspect_identities(block, id, depth + 1, identities)?;
            }
            return Ok(());
        }
        Block::TableOfContents(_) | Block::Image(_) | Block::PageBreak => return Ok(()),
    };
    for change in inlines
        .iter()
        .filter_map(|inline| inline.tracked_change.as_ref())
        .filter(|change| id.is_none_or(|id| id == change.id))
    {
        let has_break = matches!(change.kind, TrackedChangeKind::ParagraphBreak { .. });
        if has_break && (depth != 0 || !matches!(block, Block::Paragraph(_))) {
            return Err(invalid("the marker is outside a top-level paragraph"));
        }
        let identity = identities.entry(&change.id).or_insert(RevisionIdentity {
            first: change,
            has_break: false,
            has_deletion: false,
            mismatched: false,
        });
        identity.has_break |= has_break;
        identity.has_deletion |= change.kind == TrackedChangeKind::Deletion;
        identity.mismatched |= !same_revision(identity.first, change);
    }
    Ok(())
}

fn same_revision(left: &TrackedChange, right: &TrackedChange) -> bool {
    left.id == right.id && left.author == right.author && left.created_at == right.created_at
}

fn validate_pair(
    blocks: &[Block],
    right_index: usize,
    resolution: TrackedChangeResolution,
) -> Result<(), DocumentError> {
    let invalid_pair = || invalid("the matching marker is missing from the adjacent paragraph");
    let (Some(Block::Paragraph(left)), Some(Block::Paragraph(right))) = (
        right_index
            .checked_sub(1)
            .and_then(|index| blocks.get(index)),
        blocks.get(right_index),
    ) else {
        return Err(invalid_pair());
    };
    let (Some(after), Some(before)) = (
        left.inlines
            .last()
            .and_then(|inline| inline.paragraph_break_change()),
        right
            .inlines
            .first()
            .and_then(|inline| inline.paragraph_break_change()),
    ) else {
        return Err(invalid_pair());
    };
    let matching_ordinals = matches!(
        (after.kind, before.kind),
        (
            TrackedChangeKind::ParagraphBreak { ordinal: left, side: ParagraphBreakSide::After },
            TrackedChangeKind::ParagraphBreak { ordinal: right, side: ParagraphBreakSide::Before }
        ) if left == right
    );
    if !matching_ordinals || !same_revision(after, before) {
        return Err(invalid_pair());
    }
    if resolution == TrackedChangeResolution::Reject
        && (left.style != right.style || left.format != right.format || right.bookmark_id.is_some())
    {
        return Err(invalid(
            "joining the paragraphs would discard formatting or a bookmark",
        ));
    }
    Ok(())
}

pub(super) fn join_paragraphs(blocks: &mut Vec<Block>, joins: Vec<usize>) {
    if joins.is_empty() {
        return;
    }
    let mut merged = Vec::with_capacity(blocks.len() - joins.len());
    let mut joins = joins.into_iter().peekable();
    for (index, block) in std::mem::take(blocks).into_iter().enumerate() {
        if joins.next_if_eq(&index).is_some() {
            let (Some(Block::Paragraph(left)), Block::Paragraph(right)) =
                (merged.last_mut(), block)
            else {
                unreachable!("paragraph joins were validated before resolving revisions");
            };
            left.inlines.extend(right.inlines);
        } else {
            merged.push(block);
        }
    }
    *blocks = merged;
}

fn invalid(reason: &'static str) -> DocumentError {
    DocumentError::InvalidTrackedParagraphBreak { reason }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, DocumentCommand, Inline, Paragraph, ParagraphAlignment, UndoStack};

    fn paragraph(inlines: Vec<Inline>) -> Block {
        Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: "body".into(),
            format: Default::default(),
            inlines,
        })
    }

    fn text_run(change: &TrackedChange, text: &str) -> Inline {
        Inline {
            tracked_change: Some(change.clone()),
            ..Inline::text(text)
        }
    }

    fn insertion_draft() -> (Document, TrackedChange) {
        let change = TrackedChange::new(TrackedChangeKind::Insertion);
        let boundary =
            |ordinal, side| Inline::tracked_paragraph_break(change.clone(), ordinal, side);
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            paragraph(vec![Inline::text("Unrelated first paragraph")]),
            paragraph(vec![
                Inline::text("Left "),
                text_run(&change, "first"),
                boundary(0, ParagraphBreakSide::After),
            ]),
            paragraph(vec![
                boundary(0, ParagraphBreakSide::Before),
                boundary(1, ParagraphBreakSide::After),
            ]),
            paragraph(vec![
                boundary(1, ParagraphBreakSide::Before),
                text_run(&change, "last"),
                Inline::text(" right"),
            ]),
            paragraph(vec![Inline::text("Unrelated last paragraph")]),
        ];
        (document, change)
    }

    #[test]
    fn native_paragraph_break_metadata_keeps_the_existing_inline_and_revision_schema() {
        let insertion = TrackedChange::new(TrackedChangeKind::Insertion);
        let marker =
            Inline::tracked_paragraph_break(insertion.clone(), 0, ParagraphBreakSide::After);
        let json = serde_json::to_value(&marker).unwrap();
        assert_eq!(json["text"], "");
        assert_eq!(json["tracked_change"]["id"], insertion.id);
        assert_eq!(
            json["tracked_change"]["kind"],
            serde_json::json!({"paragraph_break": {"ordinal": 0, "side": "after"}})
        );
        assert_eq!(serde_json::from_value::<Inline>(json).unwrap(), marker);
        assert_eq!(
            serde_json::to_value(&insertion).unwrap()["kind"],
            "insertion"
        );
    }

    #[test]
    fn accepting_or_rejecting_one_multiline_insertion_is_one_undo_step() {
        let (draft, change) = insertion_draft();
        for (command, expected) in [
            (
                DocumentCommand::AcceptTrackedChange {
                    id: change.id.clone(),
                },
                vec![
                    paragraph(vec![Inline::text("Left "), Inline::text("first")]),
                    paragraph(vec![]),
                    paragraph(vec![Inline::text("last"), Inline::text(" right")]),
                ],
            ),
            (
                DocumentCommand::RejectTrackedChange {
                    id: change.id.clone(),
                },
                vec![paragraph(vec![
                    Inline::text("Left "),
                    Inline::text(" right"),
                ])],
            ),
        ] {
            let mut document = draft.clone();
            let mut undo = UndoStack::default();
            undo.apply(&mut document, command).unwrap();
            let resolved = document.clone();
            let blocks = &document.sections[0].blocks;
            assert_eq!(blocks[0], draft.sections[0].blocks[0]);
            assert_eq!(blocks[1..blocks.len() - 1], expected);
            assert_eq!(blocks.last(), draft.sections[0].blocks.last());
            undo.undo(&mut document).unwrap();
            assert_eq!(document, draft);
            undo.redo(&mut document).unwrap();
            assert_eq!(document, resolved);
        }
    }

    #[test]
    fn separate_replacement_deletion_is_preserved_and_all_review_resolves_both() {
        let (mut draft, insertion) = insertion_draft();
        let deletion = TrackedChange::new(TrackedChangeKind::Deletion);
        let Block::Paragraph(left) = &mut draft.sections[0].blocks[1] else {
            panic!("expected paragraph");
        };
        left.inlines.insert(1, text_run(&deletion, "selected"));

        let mut only_insertion = draft.clone();
        only_insertion
            .apply_command(DocumentCommand::RejectTrackedChange { id: insertion.id })
            .unwrap();
        assert_eq!(
            only_insertion.sections[0].blocks[1],
            paragraph(vec![
                Inline::text("Left "),
                text_run(&deletion, "selected"),
                Inline::text(" right"),
            ])
        );

        let mut rejected = draft.clone();
        rejected
            .apply_command(DocumentCommand::RejectAllTrackedChanges)
            .unwrap();
        assert_eq!(
            rejected.sections[0].blocks[1],
            paragraph(vec![
                Inline::text("Left "),
                Inline::text("selected"),
                Inline::text(" right"),
            ])
        );

        draft
            .apply_command(DocumentCommand::AcceptAllTrackedChanges)
            .unwrap();
        assert_eq!(
            draft.sections[0].blocks[1..4],
            [
                paragraph(vec![Inline::text("Left "), Inline::text("first")]),
                paragraph(vec![]),
                paragraph(vec![Inline::text("last"), Inline::text(" right")]),
            ]
        );
    }

    #[test]
    fn unsafe_or_duplicated_breaks_fail_before_any_text_is_resolved() {
        let (draft, change) = insertion_draft();
        let mut detached = draft.clone();
        detached.sections[0].blocks.insert(
            3,
            paragraph(vec![Inline::text("Unrelated intervening text")]),
        );
        let mut duplicate = draft.clone();
        duplicate.sections[0]
            .blocks
            .extend(draft.sections[0].blocks[1..4].iter().cloned());
        let mut different_ordinal = draft.clone();
        let Block::Paragraph(right) = &mut different_ordinal.sections[0].blocks[3] else {
            panic!("expected paragraph");
        };
        right.inlines[0] =
            Inline::tracked_paragraph_break(change.clone(), 0, ParagraphBreakSide::Before);
        let mut reused_id = draft.clone();
        let Block::Paragraph(right) = &mut reused_id.sections[0].blocks[3] else {
            panic!("expected paragraph");
        };
        let mut unrelated_change = change.clone();
        unrelated_change.author = "Another author".to_owned();
        right
            .inlines
            .push(text_run(&unrelated_change, "Unrelated revision"));

        for unsafe_draft in [detached, duplicate, different_ordinal, reused_id] {
            for command in [
                DocumentCommand::AcceptTrackedChange {
                    id: change.id.clone(),
                },
                DocumentCommand::RejectTrackedChange {
                    id: change.id.clone(),
                },
                DocumentCommand::RejectAllTrackedChanges,
            ] {
                let mut document = unsafe_draft.clone();
                assert!(matches!(
                    document.apply_command(command),
                    Err(DocumentError::InvalidTrackedParagraphBreak { .. })
                ));
                assert_eq!(document, unsafe_draft);
            }
        }
    }

    #[test]
    fn accept_keeps_new_paragraph_format_and_reject_will_not_discard_it() {
        let (mut draft, change) = insertion_draft();
        let Block::Paragraph(right) = &mut draft.sections[0].blocks[3] else {
            panic!("expected paragraph");
        };
        right.format.alignment = Some(ParagraphAlignment::Center);
        right.bookmark_id = Some("new-bookmark".to_owned());
        let before = draft.clone();
        assert!(matches!(
            draft.apply_command(DocumentCommand::RejectTrackedChange {
                id: change.id.clone()
            }),
            Err(DocumentError::InvalidTrackedParagraphBreak { .. })
        ));
        assert_eq!(draft, before);
        draft
            .apply_command(DocumentCommand::AcceptTrackedChange { id: change.id })
            .unwrap();
        let Block::Paragraph(right) = &draft.sections[0].blocks[3] else {
            panic!("expected paragraph");
        };
        assert_eq!(right.format.alignment, Some(ParagraphAlignment::Center));
        assert_eq!(right.bookmark_id.as_deref(), Some("new-bookmark"));
        assert_eq!(
            right.inlines,
            [Inline::text("last"), Inline::text(" right")]
        );
    }

    #[test]
    fn old_text_only_insertion_does_not_merge_existing_paragraphs() {
        let insertion = TrackedChange::new(TrackedChangeKind::Insertion);
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            paragraph(vec![Inline::text("Left"), text_run(&insertion, "first")]),
            paragraph(vec![text_run(&insertion, "last"), Inline::text("Right")]),
        ];
        document
            .apply_command(DocumentCommand::RejectTrackedChange { id: insertion.id })
            .unwrap();
        assert_eq!(
            document.sections[0].blocks,
            [
                paragraph(vec![Inline::text("Left")]),
                paragraph(vec![Inline::text("Right")]),
            ]
        );
    }

    #[test]
    fn adjacent_groups_with_the_same_ordinal_stay_independently_reviewable() {
        let earlier = TrackedChange::new(TrackedChangeKind::Insertion);
        let later = TrackedChange::new(TrackedChangeKind::Insertion);
        let delimiter =
            |change: &TrackedChange, side| Inline::tracked_paragraph_break(change.clone(), 0, side);
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            paragraph(vec![
                Inline::text("Left"),
                delimiter(&earlier, ParagraphBreakSide::After),
            ]),
            paragraph(vec![
                delimiter(&earlier, ParagraphBreakSide::Before),
                text_run(&earlier, "earlier"),
                delimiter(&later, ParagraphBreakSide::After),
            ]),
            paragraph(vec![
                delimiter(&later, ParagraphBreakSide::Before),
                text_run(&later, "later"),
                Inline::text("Right"),
            ]),
        ];
        document.validate_tracked_paragraph_boundaries().unwrap();
        document
            .apply_command(DocumentCommand::RejectTrackedChange { id: later.id })
            .unwrap();
        document.validate_tracked_paragraph_boundaries().unwrap();
        assert_eq!(
            document.sections[0].blocks[1],
            paragraph(vec![
                delimiter(&earlier, ParagraphBreakSide::Before),
                text_run(&earlier, "earlier"),
                Inline::text("Right"),
            ])
        );
        document
            .apply_command(DocumentCommand::RejectTrackedChange { id: earlier.id })
            .unwrap();
        assert_eq!(
            document.sections[0].blocks,
            [paragraph(vec![Inline::text("Left"), Inline::text("Right")])]
        );
    }

    #[test]
    fn document_batches_validate_only_the_complete_topology_and_roll_back_invalid_edits() {
        let (draft, _) = insertion_draft();
        let changed_blocks = &draft.sections[0].blocks[1..4];
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![paragraph(vec![Inline::text("Left  right")])];
        let before = document.clone();
        let paste = vec![
            DocumentCommand::ReplaceBlock {
                section_index: 0,
                block_index: 0,
                block: changed_blocks[0].clone(),
            },
            DocumentCommand::InsertBlock {
                section_index: 0,
                block_index: 1,
                block: changed_blocks[1].clone(),
            },
            DocumentCommand::InsertBlock {
                section_index: 0,
                block_index: 2,
                block: changed_blocks[2].clone(),
            },
        ];
        let mut undo = UndoStack::default();
        assert!(undo.apply_commands(&mut document, paste).unwrap());
        assert_eq!(document.sections[0].blocks, changed_blocks);
        let pending = document.clone();
        let insert_contents = DocumentCommand::InsertOrUpdateTableOfContents {
            section_index: 0,
            block_index: 1,
        };
        assert!(matches!(
            undo.apply_commands(
                &mut document,
                vec![
                    DocumentCommand::UpdateTitle {
                        title: "Not committed".to_owned()
                    },
                    insert_contents.clone(),
                ]
            ),
            Err(DocumentError::InvalidTrackedParagraphBreak { .. })
        ));
        assert!(matches!(
            document.apply_command(insert_contents),
            Err(DocumentError::InvalidTrackedParagraphBreak { .. })
        ));
        assert_eq!(document, pending);
        undo.undo(&mut document).unwrap();
        assert_eq!(document, before);
    }
}
