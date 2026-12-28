use jiff::{civil::Date, tz::Offset, Timestamp};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    OnceLock,
};
use thiserror::Error;
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;

mod tracked_paragraphs;

/// Reads the dimensions from a JPEG frame header before the first scan.
pub fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut remaining = bytes.strip_prefix(&[0xFF, 0xD8])?;
    loop {
        remaining = remaining.strip_prefix(&[0xFF])?;
        // A marker may be preceded by any number of FF fill bytes.
        while let Some(rest) = remaining.strip_prefix(&[0xFF]) {
            remaining = rest;
        }
        let (&marker, rest) = remaining.split_first()?;
        remaining = rest;
        match marker {
            0x00 | 0xD8..=0xDA => return None,
            0x01 | 0xD0..=0xD7 => continue,
            _ => {}
        }
        let length = usize::from(u16::from_be_bytes(remaining.first_chunk::<2>().copied()?));
        if length < 2 {
            return None;
        }
        let segment = remaining.get(..length)?;
        if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            let &[_, _, _, y_high, y_low, x_high, x_low, components, ..] = segment else {
                return None;
            };
            if components == 0 || length != 8 + 3 * usize::from(components) {
                return None;
            }
            let width = u32::from(u16::from_be_bytes([x_high, x_low]));
            let height = u32::from(u16::from_be_bytes([y_high, y_low]));
            return (width != 0 && height != 0).then_some((width, height));
        }
        remaining = &remaining[length..];
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    pub id: Uuid,
    pub meta: DocumentMeta,
    #[serde(default, skip_serializing_if = "TrackChangesState::is_default")]
    pub track_changes: TrackChangesState,
    pub sections: Vec<Section>,
    pub styles: BTreeMap<StyleId, Style>,
    pub lists: BTreeMap<String, ListDefinition>,
    pub assets: BTreeMap<String, AssetRef>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub comments: BTreeMap<String, CommentThread>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub notes: BTreeMap<String, Note>,
    pub warnings: Vec<DocumentWarning>,
}

impl Document {
    pub fn new_untitled() -> Self {
        Self {
            id: Uuid::new_v4(),
            meta: DocumentMeta::new("Untitled Document"),
            track_changes: TrackChangesState::default(),
            sections: vec![Section::default()],
            styles: default_styles(),
            lists: default_list_definitions(),
            assets: BTreeMap::new(),
            comments: BTreeMap::new(),
            notes: BTreeMap::new(),
            warnings: Vec::new(),
        }
    }

    pub fn stats(&self) -> DocumentStats {
        let mut text = String::new();
        for section in &self.sections {
            for block in &section.blocks {
                block.push_text(&mut text, 0);
                text.push('\n');
            }
        }
        for reference in collect_ordered_note_references(&self.sections) {
            if let Some(note) = self.notes.get(&reference.id) {
                if note.kind != reference.kind {
                    continue;
                }
                text.push('\n');
                text.push_str(&note.body);
            }
        }

        let word_count = count_words(&text);
        let character_count = text.chars().filter(|ch| !ch.is_control()).count();

        DocumentStats {
            word_count,
            character_count,
            block_count: self
                .sections
                .iter()
                .map(|section| section.blocks.len())
                .sum(),
        }
    }

    pub fn style(&self, style_id: &StyleId) -> Option<&Style> {
        self.styles.get(style_id)
    }

    pub fn register_style(&mut self, style: Style) -> Result<(), DocumentError> {
        validate_non_empty("style id", style.id.as_str())?;
        validate_non_empty("style name", &style.name)?;
        self.styles.insert(style.id.clone(), style);
        self.touch();
        Ok(())
    }

    pub fn apply_command(&mut self, command: DocumentCommand) -> Result<(), DocumentError> {
        if matches!(
            command,
            DocumentCommand::InsertBlock { .. }
                | DocumentCommand::ReplaceBlock { .. }
                | DocumentCommand::DeleteBlock { .. }
                | DocumentCommand::InsertOrUpdateTableOfContents { .. }
                | DocumentCommand::InsertNote { .. }
                | DocumentCommand::UpdatePageRegion { .. }
        ) {
            self.apply_commands(vec![command]).map(|_| ())
        } else {
            self.apply_command_batch([command])
        }
    }

    /// Validate the identities and positions of recorded paragraph boundary pairs.
    pub fn validate_tracked_paragraph_boundaries(&self) -> Result<(), DocumentError> {
        if self.sections.iter().any(|section| {
            section.page_regions.all().iter().any(|region| {
                region.blocks.iter().any(|block| {
                    let PageRegionBlock::Paragraph(paragraph) = block;
                    tracked_paragraphs::has_boundary_inline(&paragraph.inlines)
                })
            })
        }) {
            return Err(DocumentError::InvalidTrackedParagraphBreak {
                reason: "the marker is outside a top-level paragraph",
            });
        }
        tracked_paragraphs::plan_joins(&self.sections, None, TrackedChangeResolution::Accept)
            .map(|_| ())
    }

    /// Applies a logical edit atomically, returning whether it changed the document.
    pub fn apply_commands(
        &mut self,
        commands: Vec<DocumentCommand>,
    ) -> Result<bool, DocumentError> {
        let Some(candidate) = self.stage_commands(commands)? else {
            return Ok(false);
        };
        *self = candidate;
        Ok(true)
    }

    fn stage_commands(
        &self,
        commands: Vec<DocumentCommand>,
    ) -> Result<Option<Self>, DocumentError> {
        if commands.is_empty() {
            return Ok(None);
        }
        let mut candidate = self.clone();
        candidate.apply_command_batch(commands)?;
        // A single editor batch can create or relocate both sides of a break.
        // Check the completed document before committing it to the undo stack.
        candidate.validate_tracked_paragraph_boundaries()?;
        candidate.meta.modified_at = self.meta.modified_at;
        if candidate == *self {
            return Ok(None);
        }
        candidate.touch();
        Ok(Some(candidate))
    }

    fn apply_command_batch(
        &mut self,
        commands: impl IntoIterator<Item = DocumentCommand>,
    ) -> Result<(), DocumentError> {
        // A later command in the same edit may restore an anchor removed earlier.
        let mut prune_references = false;
        for command in commands {
            self.apply_unpruned_command(command, &mut prune_references)?;
        }
        if prune_references {
            self.prune_unanchored_comments();
            self.prune_unreferenced_notes();
        }
        Ok(())
    }

    fn apply_unpruned_command(
        &mut self,
        command: DocumentCommand,
        prune_references: &mut bool,
    ) -> Result<(), DocumentError> {
        match command {
            DocumentCommand::UpdateTitle { title } => {
                let title = sanitize_model_text(&title);
                validate_non_empty("title", &title)?;
                self.meta.title = title;
                self.touch();
                Ok(())
            }
            DocumentCommand::InsertBlock {
                section_index,
                block_index,
                mut block,
            } => {
                let section = self
                    .sections
                    .get_mut(section_index)
                    .ok_or(DocumentError::SectionOutOfBounds { section_index })?;
                if block_index > section.blocks.len() {
                    return Err(DocumentError::BlockOutOfBounds { block_index });
                }
                normalize_comment_anchors_in_block(&mut block, 0);
                sanitize_block_model_text(&mut block, 0);
                section.blocks.insert(block_index, block);
                *prune_references = true;
                self.touch();
                Ok(())
            }
            DocumentCommand::ReplaceBlock {
                section_index,
                block_index,
                mut block,
            } => {
                let section = self
                    .sections
                    .get_mut(section_index)
                    .ok_or(DocumentError::SectionOutOfBounds { section_index })?;
                let slot = section
                    .blocks
                    .get_mut(block_index)
                    .ok_or(DocumentError::BlockOutOfBounds { block_index })?;
                normalize_comment_anchors_in_block(&mut block, 0);
                sanitize_block_model_text(&mut block, 0);
                *slot = block;
                *prune_references = true;
                self.touch();
                Ok(())
            }
            DocumentCommand::DeleteBlock {
                section_index,
                block_index,
            } => {
                let section = self
                    .sections
                    .get_mut(section_index)
                    .ok_or(DocumentError::SectionOutOfBounds { section_index })?;
                if block_index >= section.blocks.len() {
                    return Err(DocumentError::BlockOutOfBounds { block_index });
                }
                section.blocks.remove(block_index);
                *prune_references = true;
                self.touch();
                Ok(())
            }
            DocumentCommand::InsertOrUpdateTableOfContents {
                section_index,
                block_index,
            } => {
                let used_bookmark_ids = collect_safe_bookmark_id_counts(&self.sections);
                let section = self
                    .sections
                    .get_mut(section_index)
                    .ok_or(DocumentError::SectionOutOfBounds { section_index })?;
                if block_index > section.blocks.len() {
                    return Err(DocumentError::BlockOutOfBounds { block_index });
                }
                let existing_index = if matches!(
                    section.blocks.get(block_index),
                    Some(Block::TableOfContents(_))
                ) {
                    Some(block_index)
                } else {
                    section
                        .blocks
                        .iter()
                        .position(|block| matches!(block, Block::TableOfContents(_)))
                };
                let existing_title =
                    existing_index.and_then(|index| match &section.blocks[index] {
                        Block::TableOfContents(table_of_contents) => {
                            sanitized_table_of_contents_title(&table_of_contents.title)
                        }
                        _ => None,
                    });
                let mut toc = build_table_of_contents(section, &used_bookmark_ids);
                if let Some(title) = existing_title {
                    toc.title = title;
                }
                if let Some(existing_index) = existing_index {
                    section.blocks[existing_index] = Block::TableOfContents(toc);
                } else {
                    section
                        .blocks
                        .insert(block_index, Block::TableOfContents(toc));
                }
                self.touch();
                Ok(())
            }
            DocumentCommand::UpdateTableOfContents {
                section_index,
                block_index,
                title,
                entries,
            } => {
                let used_bookmark_ids = collect_safe_bookmark_id_counts(&self.sections);
                let section = self
                    .sections
                    .get_mut(section_index)
                    .ok_or(DocumentError::SectionOutOfBounds { section_index })?;
                edit_table_of_contents(section, block_index, title, entries, &used_bookmark_ids)?;
                self.touch();
                Ok(())
            }
            DocumentCommand::RemoveTableOfContents {
                section_index,
                block_index,
            } => {
                let section = self
                    .sections
                    .get_mut(section_index)
                    .ok_or(DocumentError::SectionOutOfBounds { section_index })?;
                require_table_of_contents(section, block_index)?;
                section.blocks.remove(block_index);
                self.touch();
                Ok(())
            }
            DocumentCommand::UpdatePageSetup {
                section_index,
                page,
            } => {
                page.validate()?;
                let section = self
                    .sections
                    .get_mut(section_index)
                    .ok_or(DocumentError::SectionOutOfBounds { section_index })?;
                section.page = page;
                self.touch();
                Ok(())
            }
            DocumentCommand::UpdatePageRegion {
                section_index,
                region,
                mut blocks,
            } => {
                for block in &mut blocks {
                    sanitize_page_region_block_model_text(block);
                }
                let section = self
                    .sections
                    .get_mut(section_index)
                    .ok_or(DocumentError::SectionOutOfBounds { section_index })?;
                let slot = section.page_regions.region_mut(region);
                if slot.read_only {
                    return Err(DocumentError::ReadOnlyPageRegion { region });
                }
                slot.blocks = blocks;
                self.touch();
                Ok(())
            }
            DocumentCommand::SetDifferentFirstPage {
                section_index,
                enabled,
            } => {
                let section = self
                    .sections
                    .get_mut(section_index)
                    .ok_or(DocumentError::SectionOutOfBounds { section_index })?;
                section.page_regions.different_first_page = enabled;
                self.touch();
                Ok(())
            }
            DocumentCommand::SetDifferentEvenPages {
                section_index,
                enabled,
            } => {
                let section = self
                    .sections
                    .get_mut(section_index)
                    .ok_or(DocumentError::SectionOutOfBounds { section_index })?;
                section.page_regions.different_even_pages = enabled;
                self.touch();
                Ok(())
            }
            DocumentCommand::UpdateStyle { style } => self.register_style(style),
            DocumentCommand::SetTrackChangesRecording { enabled } => {
                self.track_changes.recording = enabled;
                self.touch();
                Ok(())
            }
            DocumentCommand::AcceptTrackedChange { id } => {
                self.resolve_tracked_change(&id, TrackedChangeResolution::Accept)?;
                *prune_references = true;
                Ok(())
            }
            DocumentCommand::RejectTrackedChange { id } => {
                self.resolve_tracked_change(&id, TrackedChangeResolution::Reject)?;
                *prune_references = true;
                Ok(())
            }
            DocumentCommand::AcceptAllTrackedChanges => {
                if self.resolve_tracked_changes(None, TrackedChangeResolution::Accept)? {
                    *prune_references = true;
                    self.touch();
                }
                Ok(())
            }
            DocumentCommand::RejectAllTrackedChanges => {
                if self.resolve_tracked_changes(None, TrackedChangeResolution::Reject)? {
                    *prune_references = true;
                    self.touch();
                }
                Ok(())
            }
            DocumentCommand::InsertNote {
                section_index,
                block_index,
                inline_index,
                id,
                kind,
                body,
                label,
            } => {
                let id = validate_note_id(&id)?;
                if self.notes.contains_key(&id) {
                    return Err(DocumentError::NoteAlreadyExists { id });
                }
                if self.notes.len() >= MAX_NOTES {
                    return Err(DocumentError::TooManyNotes { max: MAX_NOTES });
                }
                let body = validate_note_body(&sanitize_model_text(&body))?;
                let label = match label {
                    Some(label) => validate_note_label(&sanitize_model_text(&label))?,
                    None => self.next_note_label(kind),
                };
                self.insert_note_reference(
                    section_index,
                    block_index,
                    inline_index,
                    InlineNoteReference {
                        id: id.clone(),
                        kind,
                        label,
                    },
                )?;
                self.notes.insert(id.clone(), Note { id, kind, body });
                self.touch();
                Ok(())
            }
            DocumentCommand::AddNote { id, kind, body } => {
                let id = validate_note_id(&id)?;
                if self.notes.contains_key(&id) {
                    return Err(DocumentError::NoteAlreadyExists { id });
                }
                if self.notes.len() >= MAX_NOTES {
                    return Err(DocumentError::TooManyNotes { max: MAX_NOTES });
                }
                if !note_is_referenced_with_kind(&self.sections, &id, kind) {
                    return Err(DocumentError::NoteNotReferenced { id });
                }
                let body = validate_note_body(&sanitize_model_text(&body))?;
                self.notes.insert(id.clone(), Note { id, kind, body });
                self.touch();
                Ok(())
            }
            DocumentCommand::UpdateNote { id, body } => {
                let id = validate_note_id(&id)?;
                let body = validate_note_body(&sanitize_model_text(&body))?;
                let note = self
                    .notes
                    .get_mut(&id)
                    .ok_or_else(|| DocumentError::NoteNotFound { id: id.clone() })?;
                note.body = body;
                self.touch();
                Ok(())
            }
            DocumentCommand::DeleteNote { id } => {
                let id = validate_note_id(&id)?;
                if self.notes.remove(&id).is_none() {
                    return Err(DocumentError::NoteNotFound { id });
                }
                self.remove_note_references(&id);
                self.touch();
                Ok(())
            }
            DocumentCommand::AddComment { id, author, body } => {
                let id = validate_comment_id(&id)?;
                if self.comments.contains_key(&id) {
                    return Err(DocumentError::CommentAlreadyExists { id });
                }
                let body = validate_comment_body(&sanitize_model_text(&body))?;
                let author = author.map(|value| sanitize_model_text(&value));
                let author = normalize_comment_author(author.as_deref())?;
                if !collect_comment_anchor_ids(&self.sections).contains(&id) {
                    return Err(DocumentError::CommentNotAnchored { id });
                }
                let now = Timestamp::now();
                self.comments.insert(
                    id.clone(),
                    CommentThread {
                        id,
                        author,
                        body,
                        created_at: now,
                        updated_at: now,
                        resolved: false,
                    },
                );
                self.touch();
                Ok(())
            }
            DocumentCommand::SetCommentResolved { id, resolved } => {
                let id = validate_comment_id(&id)?;
                let comment = self
                    .comments
                    .get_mut(&id)
                    .ok_or_else(|| DocumentError::CommentNotFound { id: id.clone() })?;
                comment.resolved = resolved;
                comment.updated_at = Timestamp::now();
                self.touch();
                Ok(())
            }
            DocumentCommand::DeleteComment { id } => {
                let id = validate_comment_id(&id)?;
                if self.comments.remove(&id).is_none() {
                    return Err(DocumentError::CommentNotFound { id });
                }
                self.remove_comment_anchors(&id);
                self.touch();
                Ok(())
            }
        }
    }

    fn resolve_tracked_change(
        &mut self,
        id: &str,
        resolution: TrackedChangeResolution,
    ) -> Result<(), DocumentError> {
        let id = validate_tracked_change_id(id)?;
        if !self.resolve_tracked_changes(Some(&id), resolution)? {
            return Err(DocumentError::TrackedChangeNotFound { id });
        }
        self.touch();
        Ok(())
    }

    fn resolve_tracked_changes(
        &mut self,
        id: Option<&str>,
        resolution: TrackedChangeResolution,
    ) -> Result<bool, DocumentError> {
        let joins = tracked_paragraphs::plan_joins(&self.sections, id, resolution)?;
        let mut changed = false;
        for (section, joins) in self.sections.iter_mut().zip(joins) {
            changed |= resolve_tracked_changes_in_blocks(&mut section.blocks, id, resolution, 0);
            tracked_paragraphs::join_paragraphs(&mut section.blocks, joins);
        }
        Ok(changed)
    }

    fn touch(&mut self) {
        self.meta.modified_at = Timestamp::now();
    }

    fn remove_comment_anchors(&mut self, comment_id: &str) {
        for section in &mut self.sections {
            remove_comment_anchors_from_blocks(&mut section.blocks, comment_id, 0);
        }
    }

    fn remove_note_references(&mut self, note_id: &str) {
        for section in &mut self.sections {
            remove_note_references_from_blocks(&mut section.blocks, note_id, 0);
        }
    }

    fn insert_note_reference(
        &mut self,
        section_index: usize,
        block_index: usize,
        inline_index: usize,
        reference: InlineNoteReference,
    ) -> Result<(), DocumentError> {
        let section = self
            .sections
            .get_mut(section_index)
            .ok_or(DocumentError::SectionOutOfBounds { section_index })?;
        let block = section
            .blocks
            .get_mut(block_index)
            .ok_or(DocumentError::BlockOutOfBounds { block_index })?;
        let inlines = match block {
            Block::Paragraph(paragraph) => &mut paragraph.inlines,
            Block::Heading(heading) => &mut heading.inlines,
            _ => {
                return Err(DocumentError::UnsupportedBlockForNote {
                    block_type: block.kind_name(),
                })
            }
        };
        if inline_index > inlines.len() {
            return Err(DocumentError::InlineOutOfBounds { inline_index });
        }
        inlines.insert(inline_index, Inline::note_reference(reference));
        Ok(())
    }

    fn next_note_label(&self, kind: NoteKind) -> String {
        let references = collect_ordered_note_references(&self.sections)
            .into_iter()
            .filter(|reference| reference.kind == kind)
            .collect::<Vec<_>>();
        let max_numeric_label = references
            .iter()
            .filter_map(|reference| reference.label.parse::<usize>().ok())
            .max()
            .unwrap_or(0);
        (max_numeric_label.max(references.len()) + 1).to_string()
    }

    fn prune_unanchored_comments(&mut self) {
        if self.comments.is_empty() {
            return;
        }
        let anchored = collect_comment_anchor_ids(&self.sections);
        self.comments.retain(|id, _| anchored.contains(id));
    }

    fn prune_unreferenced_notes(&mut self) {
        if self.notes.is_empty() {
            return;
        }
        let sections = &self.sections;
        self.notes
            .retain(|id, note| note_is_referenced_with_kind(sections, id, note.kind));
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentMeta {
    pub title: String,
    pub subject: Option<String>,
    pub keywords: Vec<String>,
    pub created_at: Timestamp,
    pub modified_at: Timestamp,
    pub generator: String,
}

impl DocumentMeta {
    pub fn new(title: impl Into<String>) -> Self {
        let now = Timestamp::now();
        Self {
            title: title.into(),
            subject: None,
            keywords: Vec::new(),
            created_at: now,
            modified_at: now,
            generator: "900Word".to_string(),
        }
    }

    pub fn modified_date(&self) -> Date {
        Offset::UTC.to_datetime(self.modified_at).date()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TrackChangesState {
    #[serde(default, skip_serializing_if = "is_false")]
    pub recording: bool,
}

impl TrackChangesState {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

pub const DEFAULT_COMMENT_AUTHOR: &str = "Local User";
pub const DEFAULT_TRACKED_CHANGE_AUTHOR: &str = "Local User";
pub const MAX_COMMENT_ID_LEN: usize = 64;
pub const MAX_COMMENT_BODY_CHARS: usize = 2_000;
pub const MAX_COMMENT_AUTHOR_CHARS: usize = 80;
pub const MAX_NOTE_ID_LEN: usize = 64;
pub const MAX_NOTE_BODY_CHARS: usize = 4_000;
pub const MAX_NOTE_LABEL_CHARS: usize = 16;
pub const MAX_NOTES: usize = 512;
pub const MAX_TRACKED_CHANGE_ID_LEN: usize = 64;
pub const MAX_TABLE_OF_CONTENTS_TITLE_CHARS: usize = 120;
pub const MAX_TABLE_OF_CONTENTS_ENTRY_TEXT_CHARS: usize = 240;
pub const MAX_TABLE_OF_CONTENTS_ENTRIES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentThread {
    pub id: String,
    pub author: String,
    pub body: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[serde(default, skip_serializing_if = "is_false")]
    pub resolved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub kind: NoteKind,
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    Footnote,
    Endnote,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineNoteReference {
    pub id: String,
    pub kind: NoteKind,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackedChange {
    pub id: String,
    pub kind: TrackedChangeKind,
    pub author: String,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackedChangeKind {
    Insertion,
    Deletion,
    /// One side of a paragraph boundary added by an insertion revision.
    ParagraphBreak {
        ordinal: u16,
        side: ParagraphBreakSide,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParagraphBreakSide {
    Before,
    After,
}

impl TrackedChange {
    pub fn new(kind: TrackedChangeKind) -> Self {
        Self {
            id: format!("chg-{}", Uuid::new_v4().simple()),
            kind,
            author: DEFAULT_TRACKED_CHANGE_AUTHOR.to_string(),
            created_at: Timestamp::now(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub id: Uuid,
    pub blocks: Vec<Block>,
    pub page: PageSetup,
    #[serde(default, skip_serializing_if = "PageRegions::is_default")]
    pub page_regions: PageRegions,
}

impl Default for Section {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            blocks: vec![Block::Paragraph(Paragraph {
                bookmark_id: None,
                style: StyleId::from("body"),
                format: ParagraphFormat::default(),
                inlines: Vec::new(),
            })],
            page: PageSetup::default(),
            page_regions: PageRegions::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageSetup {
    pub width_mm: u16,
    pub height_mm: u16,
    pub margin_top_mm: u16,
    pub margin_right_mm: u16,
    pub margin_bottom_mm: u16,
    pub margin_left_mm: u16,
}

impl Default for PageSetup {
    fn default() -> Self {
        Self {
            width_mm: 210,
            height_mm: 297,
            margin_top_mm: 25,
            margin_right_mm: 25,
            margin_bottom_mm: 25,
            margin_left_mm: 25,
        }
    }
}

impl PageSetup {
    pub fn validate(&self) -> Result<(), DocumentError> {
        if !(50..=500).contains(&self.width_mm) || !(50..=500).contains(&self.height_mm) {
            return Err(DocumentError::InvalidPageSetup {
                reason: "page dimensions must be between 50mm and 500mm",
            });
        }
        if [
            self.margin_top_mm,
            self.margin_right_mm,
            self.margin_bottom_mm,
            self.margin_left_mm,
        ]
        .iter()
        .any(|margin| *margin > 100)
        {
            return Err(DocumentError::InvalidPageSetup {
                reason: "page margins must be 100mm or less",
            });
        }
        if self.margin_left_mm + self.margin_right_mm >= self.width_mm {
            return Err(DocumentError::InvalidPageSetup {
                reason: "horizontal margins must fit within page width",
            });
        }
        if self.margin_top_mm + self.margin_bottom_mm >= self.height_mm {
            return Err(DocumentError::InvalidPageSetup {
                reason: "vertical margins must fit within page height",
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PageRegions {
    #[serde(default, skip_serializing_if = "PageRegion::is_default")]
    pub header: PageRegion,
    #[serde(default, skip_serializing_if = "PageRegion::is_default")]
    pub footer: PageRegion,
    #[serde(default, skip_serializing_if = "PageRegion::is_default")]
    pub first_header: PageRegion,
    #[serde(default, skip_serializing_if = "PageRegion::is_default")]
    pub first_footer: PageRegion,
    #[serde(default, skip_serializing_if = "is_false")]
    pub different_first_page: bool,
    #[serde(default, skip_serializing_if = "PageRegion::is_default")]
    pub even_header: PageRegion,
    #[serde(default, skip_serializing_if = "PageRegion::is_default")]
    pub even_footer: PageRegion,
    #[serde(default, skip_serializing_if = "is_false")]
    pub different_even_pages: bool,
}

impl PageRegions {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn region(&self, kind: PageRegionKind) -> &PageRegion {
        match kind {
            PageRegionKind::Header => &self.header,
            PageRegionKind::Footer => &self.footer,
            PageRegionKind::FirstHeader => &self.first_header,
            PageRegionKind::FirstFooter => &self.first_footer,
            PageRegionKind::EvenHeader => &self.even_header,
            PageRegionKind::EvenFooter => &self.even_footer,
        }
    }

    pub fn region_mut(&mut self, kind: PageRegionKind) -> &mut PageRegion {
        match kind {
            PageRegionKind::Header => &mut self.header,
            PageRegionKind::Footer => &mut self.footer,
            PageRegionKind::FirstHeader => &mut self.first_header,
            PageRegionKind::FirstFooter => &mut self.first_footer,
            PageRegionKind::EvenHeader => &mut self.even_header,
            PageRegionKind::EvenFooter => &mut self.even_footer,
        }
    }

    fn all(&self) -> [&PageRegion; 6] {
        [
            self.header(),
            self.footer(),
            self.first_header(),
            self.first_footer(),
            self.even_header(),
            self.even_footer(),
        ]
    }

    pub fn has_content(&self) -> bool {
        self.all().into_iter().any(PageRegion::has_content)
    }

    pub fn has_read_only_content(&self) -> bool {
        self.all().into_iter().any(|region| region.read_only)
    }

    pub fn header(&self) -> &PageRegion {
        &self.header
    }

    pub fn footer(&self) -> &PageRegion {
        &self.footer
    }

    pub fn first_header(&self) -> &PageRegion {
        &self.first_header
    }

    pub fn first_footer(&self) -> &PageRegion {
        &self.first_footer
    }

    pub fn even_header(&self) -> &PageRegion {
        &self.even_header
    }

    pub fn even_footer(&self) -> &PageRegion {
        &self.even_footer
    }

    /// Select regions by the one-based page in the original document. An
    /// enabled but empty override intentionally suppresses the default.
    pub fn for_page_in_section(
        &self,
        page_number: usize,
        first_in_section: bool,
    ) -> (&PageRegion, &PageRegion) {
        if self.different_first_page && first_in_section {
            (self.first_header(), self.first_footer())
        } else if self.different_even_pages && page_number > 0 && page_number.is_multiple_of(2) {
            (self.even_header(), self.even_footer())
        } else {
            (self.header(), self.footer())
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PageRegion {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<PageRegionBlock>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub read_only: bool,
}

impl PageRegion {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    pub fn has_content(&self) -> bool {
        !self.blocks.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageRegionKind {
    Header,
    Footer,
    FirstHeader,
    FirstFooter,
    EvenHeader,
    EvenFooter,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
pub enum PageRegionBlock {
    Paragraph(PageRegionParagraph),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageRegionParagraph {
    pub inlines: Vec<Inline>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
pub enum Block {
    Paragraph(Paragraph),
    Heading(Heading),
    TableOfContents(TableOfContents),
    List(ListBlock),
    Table(Table),
    Image(ImageBlock),
    PageBreak,
}

impl Block {
    fn kind_name(&self) -> &'static str {
        match self {
            Block::Paragraph(_) => "Paragraph",
            Block::Heading(_) => "Heading",
            Block::TableOfContents(_) => "TableOfContents",
            Block::List(_) => "List",
            Block::Table(_) => "Table",
            Block::Image(_) => "Image",
            Block::PageBreak => "PageBreak",
        }
    }

    fn push_text(&self, output: &mut String, depth: usize) {
        if depth > MAX_BLOCK_DEPTH {
            return;
        }
        match self {
            Block::Paragraph(paragraph) => paragraph.push_text(output),
            Block::Heading(heading) => heading.push_text(output),
            Block::TableOfContents(table_of_contents) => table_of_contents.push_text(output),
            Block::List(list) => {
                for item in &list.items {
                    for block in &item.blocks {
                        block.push_text(output, depth + 1);
                        output.push('\n');
                    }
                }
            }
            Block::Table(table) => {
                for row in &table.rows {
                    for cell in &row.cells {
                        for block in &cell.blocks {
                            block.push_text(output, depth + 1);
                            output.push('\t');
                        }
                    }
                    output.push('\n');
                }
            }
            Block::Image(image) => {
                if let Some(alt_text) = &image.alt_text {
                    output.push_str(alt_text);
                }
                if let Some(caption) = image.presentation.caption.as_deref() {
                    if !caption.trim().is_empty() {
                        if image
                            .alt_text
                            .as_deref()
                            .is_some_and(|alt| !alt.trim().is_empty())
                        {
                            output.push('\n');
                        }
                        output.push_str(caption);
                    }
                }
            }
            Block::PageBreak => {}
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paragraph {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bookmark_id: Option<String>,
    pub style: StyleId,
    #[serde(default, skip_serializing_if = "ParagraphFormat::is_default")]
    pub format: ParagraphFormat,
    pub inlines: Vec<Inline>,
}

impl Paragraph {
    fn push_text(&self, output: &mut String) {
        for inline in &self.inlines {
            inline.push_text(output);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heading {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bookmark_id: Option<String>,
    pub level: u8,
    pub inlines: Vec<Inline>,
}

impl Heading {
    fn push_text(&self, output: &mut String) {
        for inline in &self.inlines {
            inline.push_text(output);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableOfContents {
    #[serde(default = "default_table_of_contents_title")]
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<TableOfContentsEntry>,
}

impl TableOfContents {
    pub fn new(entries: Vec<TableOfContentsEntry>) -> Self {
        Self {
            title: default_table_of_contents_title(),
            entries,
        }
    }

    fn push_text(&self, output: &mut String) {
        if !self.title.trim().is_empty() {
            output.push_str(self.title.trim());
        }
        for entry in &self.entries {
            if !output.is_empty() {
                output.push('\n');
            }
            for _ in 1..entry.level.clamp(1, 3) {
                output.push_str("  ");
            }
            output.push_str(&entry.text);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableOfContentsEntry {
    pub level: u8,
    pub text: String,
    pub target_bookmark_id: String,
}

/// An edited contents row addressed to a top-level heading in the same section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableOfContentsEntryEdit {
    pub level: u8,
    pub text: String,
    pub target_block_index: usize,
}

fn default_table_of_contents_title() -> String {
    "Contents".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inline {
    pub text: String,
    pub marks: Vec<InlineMark>,
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comment_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "InlineStyle::is_default")]
    pub style: InlineStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<PageField>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_reference: Option<InlineNoteReference>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracked_change: Option<TrackedChange>,
}

impl Inline {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: sanitize_model_text(&text.into()),
            marks: Vec::new(),
            link: None,
            comment_ids: Vec::new(),
            style: InlineStyle::default(),
            field: None,
            note_reference: None,
            tracked_change: None,
        }
    }

    pub fn field(field: PageField) -> Self {
        Self {
            text: field.fallback_text().to_string(),
            marks: Vec::new(),
            link: None,
            comment_ids: Vec::new(),
            style: InlineStyle::default(),
            field: Some(field),
            note_reference: None,
            tracked_change: None,
        }
    }

    pub fn note_reference(reference: InlineNoteReference) -> Self {
        Self {
            text: reference.label.clone(),
            marks: Vec::new(),
            link: None,
            comment_ids: Vec::new(),
            style: InlineStyle::default(),
            field: None,
            note_reference: Some(reference),
            tracked_change: None,
        }
    }

    /// Creates a zero-width marker for one side of a recorded paragraph boundary.
    pub fn tracked_paragraph_break(
        mut change: TrackedChange,
        ordinal: u16,
        side: ParagraphBreakSide,
    ) -> Self {
        change.kind = TrackedChangeKind::ParagraphBreak { ordinal, side };
        Self {
            tracked_change: Some(change),
            ..Self::text("")
        }
    }

    pub fn paragraph_break_change(&self) -> Option<&TrackedChange> {
        let change = self.tracked_change.as_ref()?;
        (matches!(change.kind, TrackedChangeKind::ParagraphBreak { .. })
            && self.text.is_empty()
            && self.marks.is_empty()
            && self.link.is_none()
            && self.comment_ids.is_empty()
            && self.style.is_default()
            && self.field.is_none()
            && self.note_reference.is_none())
        .then_some(change)
    }

    fn push_text(&self, output: &mut String) {
        if let Some(reference) = &self.note_reference {
            output.push_str(&reference.label);
        } else if let Some(field) = self.field {
            output.push_str(field.fallback_text());
        } else {
            output.push_str(&self.text);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageField {
    PageNumber,
    PageCount,
    Date,
    DateMdyShort,
    DateMdy,
    DateDmy,
    DateIso,
}

impl PageField {
    // Keep an explicit ISO format distinct from an unformatted date. Office
    // applications are free to localize the latter on opening a document.
    const DATE_PATTERNS: [(Self, &'static str); 4] = [
        (Self::DateMdyShort, "M/d/yy"),
        (Self::DateMdy, "MM/dd/yyyy"),
        (Self::DateDmy, "dd/MM/yyyy"),
        (Self::DateIso, "yyyy-MM-dd"),
    ];

    pub fn from_date_pattern(pattern: &str) -> Option<Self> {
        Self::DATE_PATTERNS
            .into_iter()
            .find_map(|(field, name)| (name == pattern).then_some(field))
    }

    pub fn date_pattern(self) -> Option<&'static str> {
        Self::DATE_PATTERNS
            .into_iter()
            .find_map(|(field, name)| (field == self).then_some(name))
    }

    pub fn display_text(self, date: Date) -> String {
        let (year, month, day) = (date.year(), date.month(), date.day());
        match self {
            Self::PageNumber | Self::PageCount => self.fallback_text().to_owned(),
            Self::Date | Self::DateIso => date.to_string(),
            Self::DateMdyShort => format!("{month}/{day}/{:02}", year.rem_euclid(100)),
            Self::DateMdy => format!("{month:02}/{day:02}/{year:04}"),
            Self::DateDmy => format!("{day:02}/{month:02}/{year:04}"),
        }
    }

    pub fn fallback_text(self) -> &'static str {
        match self {
            Self::PageNumber | Self::PageCount => "1",
            Self::Date | Self::DateIso => "1970-01-01",
            Self::DateMdyShort => "1/1/70",
            Self::DateMdy | Self::DateDmy => "01/01/1970",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct InlineStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size_pt: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight_color: Option<String>,
}

impl InlineStyle {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ParagraphFormat {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alignment: Option<ParagraphAlignment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_spacing_per_mille: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing_before_mm: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spacing_after_mm: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indent_start_mm: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indent_end_mm: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_line_indent_mm: Option<i16>,
}

impl ParagraphFormat {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParagraphAlignment {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InlineMark {
    Bold,
    Italic,
    Underline,
    Strikethrough,
    Superscript,
    Subscript,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListBlock {
    pub definition_id: String,
    pub items: Vec<ListItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListItem {
    pub level: u8,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListDefinition {
    pub ordered: bool,
    pub marker: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub column_widths: Vec<u16>,
    pub rows: Vec<TableRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableRow {
    pub cells: Vec<TableCell>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableCell {
    #[serde(default, skip_serializing_if = "TableCellPresentation::is_default")]
    pub presentation: TableCellPresentation,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TableCellPresentation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_alignment: Option<ParagraphAlignment>,
    #[serde(default, skip_serializing_if = "TableCellBorder::is_default")]
    pub border: TableCellBorder,
}

impl TableCellPresentation {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TableCellBorder {
    #[default]
    Visible,
    Hidden,
}

pub fn sanitize_table_cell_background_color(value: &str) -> Option<String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "#f1f5f9" => Some("#f1f5f9".to_string()),
        "#fff3bf" => Some("#fff3bf".to_string()),
        "#dbeafe" => Some("#dbeafe".to_string()),
        "#dcfce7" => Some("#dcfce7".to_string()),
        _ => None,
    }
}

impl TableCellBorder {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

pub const TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE: u16 = 1000;
pub const MIN_TABLE_COLUMN_WIDTH_PER_MILLE: u16 = 50;
pub const MAX_TABLE_COLUMN_WIDTH_PER_MILLE: u16 = 950;
pub const MAX_TABLE_WIDTH_COLUMNS: usize = 8;

impl Table {
    pub fn editable_column_count(&self) -> Option<usize> {
        let columns = self.rows.first()?.cells.len();
        if columns == 0 || columns > MAX_TABLE_WIDTH_COLUMNS {
            return None;
        }
        if self.rows.iter().any(|row| {
            row.cells.len() != columns
                || row.cells.iter().any(|cell| {
                    cell.blocks.is_empty()
                        || cell
                            .blocks
                            .iter()
                            .any(|block| !editable_table_cell_block(block))
                })
        }) {
            return None;
        }
        Some(columns)
    }

    pub fn sanitized_column_widths(&self) -> Option<Vec<u16>> {
        sanitize_table_column_widths(&self.column_widths, self.editable_column_count()?)
    }
}

pub fn sanitize_table_column_widths(widths: &[u16], column_count: usize) -> Option<Vec<u16>> {
    if column_count == 0 || column_count > MAX_TABLE_WIDTH_COLUMNS || widths.len() != column_count {
        return None;
    }
    if column_count == 1 {
        return (widths[0] == TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE).then(|| widths.to_vec());
    }
    if widths.iter().any(|width| {
        *width < MIN_TABLE_COLUMN_WIDTH_PER_MILLE || *width > MAX_TABLE_COLUMN_WIDTH_PER_MILLE
    }) {
        return None;
    }
    let total: u32 = widths.iter().map(|width| u32::from(*width)).sum();
    (total == u32::from(TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE)).then(|| widths.to_vec())
}

pub fn equal_table_column_widths(column_count: usize) -> Option<Vec<u16>> {
    if column_count == 0 || column_count > MAX_TABLE_WIDTH_COLUMNS {
        return None;
    }
    let base = TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE / column_count as u16;
    let remainder = TABLE_COLUMN_WIDTH_TOTAL_PER_MILLE % column_count as u16;
    Some(
        (0..column_count)
            .map(|index| base + u16::from((index as u16) < remainder))
            .collect(),
    )
}

fn editable_table_cell_block(block: &Block) -> bool {
    match block {
        Block::Paragraph(_) | Block::Heading(_) => true,
        Block::List(list) => list.items.iter().all(|item| {
            item.blocks
                .iter()
                .all(|block| matches!(block, Block::Paragraph(_) | Block::Heading(_)))
        }),
        Block::TableOfContents(_) | Block::Table(_) | Block::Image(_) | Block::PageBreak => false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageBlock {
    pub asset_id: String,
    #[serde(default, skip_serializing_if = "ImagePresentation::is_default")]
    pub presentation: ImagePresentation,
    pub alt_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImagePresentation {
    #[serde(default)]
    pub alignment: ImageAlignment,
    #[serde(default = "default_image_scale_percent")]
    pub scale_percent: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
}

impl Default for ImagePresentation {
    fn default() -> Self {
        Self {
            alignment: ImageAlignment::Inline,
            scale_percent: default_image_scale_percent(),
            caption: None,
        }
    }
}

impl ImagePresentation {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageAlignment {
    #[default]
    Inline,
    Left,
    Center,
    Right,
}

/// Office drawing extents in English Metric Units. The longer side is one
/// inch at 100%. Keep legacy square sizing if dimensions cannot be read.
pub fn scaled_image_extents_emu(dimensions: Option<(u32, u32)>, scale_percent: u16) -> (u32, u32) {
    let long_side = 9_144 * u64::from(scale_percent.clamp(25, 200));
    let (width, height) = dimensions
        .filter(|&(w, h)| w != 0 && h != 0)
        .unwrap_or((1, 1));
    let longest = u64::from(width.max(height));
    let scaled =
        |pixels: u32| ((u64::from(pixels) * long_side + longest / 2) / longest).max(1) as u32;
    (scaled(width), scaled(height))
}

fn default_image_scale_percent() -> u16 {
    100
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetRef {
    pub id: String,
    pub media_type: String,
    pub byte_len: usize,
    pub bytes: Vec<u8>,
    pub original_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StyleId(String);

impl From<&str> for StyleId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl StyleId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Style {
    pub id: StyleId,
    pub name: String,
    pub kind: StyleKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<StyleId>,
    #[serde(default, skip_serializing_if = "StyleProperties::is_default")]
    pub properties: StyleProperties,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StyleKind {
    Paragraph,
    Character,
    Table,
    Page,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StyleProperties {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paragraph: Option<ParagraphFormat>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inline: Option<InlineStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageSetup>,
}

impl StyleProperties {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DocumentCommand {
    UpdateTitle {
        title: String,
    },
    InsertBlock {
        section_index: usize,
        block_index: usize,
        block: Block,
    },
    ReplaceBlock {
        section_index: usize,
        block_index: usize,
        block: Block,
    },
    DeleteBlock {
        section_index: usize,
        block_index: usize,
    },
    InsertOrUpdateTableOfContents {
        section_index: usize,
        block_index: usize,
    },
    UpdateTableOfContents {
        section_index: usize,
        block_index: usize,
        title: String,
        entries: Vec<TableOfContentsEntryEdit>,
    },
    RemoveTableOfContents {
        section_index: usize,
        block_index: usize,
    },
    UpdatePageSetup {
        section_index: usize,
        page: PageSetup,
    },
    UpdatePageRegion {
        section_index: usize,
        region: PageRegionKind,
        blocks: Vec<PageRegionBlock>,
    },
    SetDifferentFirstPage {
        section_index: usize,
        enabled: bool,
    },
    SetDifferentEvenPages {
        section_index: usize,
        enabled: bool,
    },
    UpdateStyle {
        style: Style,
    },
    SetTrackChangesRecording {
        enabled: bool,
    },
    AcceptTrackedChange {
        id: String,
    },
    RejectTrackedChange {
        id: String,
    },
    AcceptAllTrackedChanges,
    RejectAllTrackedChanges,
    InsertNote {
        section_index: usize,
        block_index: usize,
        inline_index: usize,
        id: String,
        kind: NoteKind,
        body: String,
        label: Option<String>,
    },
    AddNote {
        id: String,
        kind: NoteKind,
        body: String,
    },
    UpdateNote {
        id: String,
        body: String,
    },
    DeleteNote {
        id: String,
    },
    AddComment {
        id: String,
        author: Option<String>,
        body: String,
    },
    SetCommentResolved {
        id: String,
        resolved: bool,
    },
    DeleteComment {
        id: String,
    },
}

const MAX_UNDO_ENTRIES: usize = 100;
const MAX_BLOCK_DEPTH: usize = 256;
const MAX_HISTORY_PREVIEW_CHARS: usize = 128;
const MAX_HISTORY_COMPARE_CHARS: usize = 512;
static NEXT_UNDO_ENTRY_ID: AtomicU64 = AtomicU64::new(1);

// Never recycle a stale history handle. AtomicU64::try_update is newer than our MSRV.
fn reserve_undo_id(counter: &AtomicU64) -> Option<u64> {
    let mut current = counter.load(Ordering::Relaxed);
    loop {
        let next = current.checked_add(1)?;
        match counter.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(id) => return Some(id),
            Err(actual) => current = actual,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct UndoStack {
    past: Vec<UndoEntry>,
    future: Vec<Document>,
}

#[derive(Debug, Clone)]
struct UndoEntry {
    id: u64,
    document: Document,
    preview: String,
    stats: OnceLock<DocumentStats>,
}

pub struct DocumentHistoryEntry<'a> {
    pub id: u64,
    pub modified_at: Timestamp,
    pub stats: DocumentStats,
    pub preview: &'a str,
}

impl UndoStack {
    pub fn apply(
        &mut self,
        document: &mut Document,
        command: DocumentCommand,
    ) -> Result<(), DocumentError> {
        self.apply_commands(document, vec![command]).map(|_| ())
    }

    /// Commits a logical edit as one undo step if it changes the document.
    pub fn apply_commands(
        &mut self,
        document: &mut Document,
        commands: Vec<DocumentCommand>,
    ) -> Result<bool, DocumentError> {
        let changed_block = commands
            .iter()
            .filter_map(|command| match command {
                DocumentCommand::InsertBlock {
                    section_index,
                    block_index,
                    ..
                }
                | DocumentCommand::ReplaceBlock {
                    section_index,
                    block_index,
                    ..
                }
                | DocumentCommand::DeleteBlock {
                    section_index,
                    block_index,
                } => Some((*section_index, *block_index)),
                _ => None,
            })
            .min();
        let Some(candidate) = document.stage_commands(commands)? else {
            return Ok(false);
        };
        let before = std::mem::replace(document, candidate);
        self.record_mutation(before, document, changed_block);
        Ok(true)
    }

    pub fn apply_mutation<F>(
        &mut self,
        document: &mut Document,
        mutation: F,
    ) -> Result<(), DocumentError>
    where
        F: FnOnce(&mut Document) -> Result<(), DocumentError>,
    {
        let mut candidate = document.clone();
        mutation(&mut candidate)?;
        candidate.validate_tracked_paragraph_boundaries()?;
        let before = std::mem::replace(document, candidate);
        self.record_mutation(before, document, None);
        Ok(())
    }

    fn record_mutation(
        &mut self,
        before: Document,
        after: &Document,
        changed_block: Option<(usize, usize)>,
    ) {
        self.push_past(before, after, changed_block);
        self.future.clear();
    }

    fn push_past(
        &mut self,
        before: Document,
        after: &Document,
        changed_block: Option<(usize, usize)>,
    ) {
        let id = reserve_undo_id(&NEXT_UNDO_ENTRY_ID).expect("undo entry ID space exhausted");
        let preview = history_preview(&before, after, changed_block);
        self.past.push(UndoEntry {
            id,
            document: before,
            preview,
            stats: OnceLock::new(),
        });
        if self.past.len() > MAX_UNDO_ENTRIES {
            self.past.remove(0);
        }
    }

    pub fn undo(&mut self, document: &mut Document) -> Result<(), DocumentError> {
        let previous = self.past.pop().ok_or(DocumentError::NothingToUndo)?;
        let before = std::mem::replace(document, previous.document);
        self.future.push(before);
        if self.future.len() > MAX_UNDO_ENTRIES {
            self.future.remove(0);
        }
        Ok(())
    }

    pub fn redo(&mut self, document: &mut Document) -> Result<(), DocumentError> {
        let next = self.future.pop().ok_or(DocumentError::NothingToRedo)?;
        let before = std::mem::replace(document, next);
        self.push_past(before, document, None);
        Ok(())
    }

    /// Browses retained undo snapshots newest first without cloning their content.
    pub fn history_entries(&self) -> impl Iterator<Item = DocumentHistoryEntry<'_>> {
        self.past.iter().rev().map(|entry| DocumentHistoryEntry {
            id: entry.id,
            modified_at: entry.document.meta.modified_at,
            stats: *entry.stats.get_or_init(|| entry.document.stats()),
            preview: &entry.preview,
        })
    }

    /// Restores a retained snapshot as one edit. An unavailable ID leaves both stacks intact.
    pub fn restore_history(&mut self, document: &mut Document, id: u64) -> bool {
        let Some(entry) = self.past.iter().find(|entry| entry.id == id) else {
            return false;
        };
        let mut restored = entry.document.clone();
        restored.touch();
        let before = std::mem::replace(document, restored);
        self.record_mutation(before, document, None);
        true
    }
}

fn history_preview(
    before: &Document,
    after: &Document,
    changed_block: Option<(usize, usize)>,
) -> String {
    if let Some((section_index, block_index)) = changed_block {
        if let Some(block) = before
            .sections
            .get(section_index)
            .and_then(|section| section.blocks.get(block_index))
        {
            let next_block = after
                .sections
                .get(section_index)
                .and_then(|section| section.blocks.get(block_index));
            let excerpt = history_block_excerpt(block, next_block);
            if !excerpt.is_empty() {
                return excerpt;
            }
        }
    }

    before
        .sections
        .iter()
        .take(4)
        .flat_map(|section| section.blocks.iter().take(12))
        .map(|block| history_block_excerpt(block, None))
        .find(|excerpt| !excerpt.is_empty())
        .unwrap_or_default()
}

fn history_block_excerpt(block: &Block, next_block: Option<&Block>) -> String {
    let start = next_block
        .map(|next| history_excerpt_start(history_block_chars(block), history_block_chars(next)))
        .unwrap_or_default();
    let mut chars = history_block_chars(block).skip(start);
    let excerpt: String = chars
        .by_ref()
        .take(MAX_HISTORY_PREVIEW_CHARS - 2)
        .filter(|ch| !ch.is_control() || ch.is_whitespace())
        .collect();
    let text = excerpt.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return text;
    }
    let start_marker = if start > 0 { "…" } else { "" };
    let end_marker = if chars.next().is_some() { "…" } else { "" };
    format!("{start_marker}{text}{end_marker}")
}

fn history_excerpt_start(
    mut before: impl Iterator<Item = char>,
    mut after: impl Iterator<Item = char>,
) -> usize {
    for offset in 0..MAX_HISTORY_COMPARE_CHARS {
        match (before.next(), after.next()) {
            (Some(left), Some(right)) if left == right => {}
            (None, None) => break,
            _ => return offset.saturating_sub(32),
        }
    }
    0
}

fn history_block_chars(block: &Block) -> impl Iterator<Item = char> + '_ {
    let (inlines, label): (&[Inline], _) = match block {
        Block::Paragraph(paragraph) => (&paragraph.inlines, None),
        Block::Heading(heading) => (&heading.inlines, None),
        Block::TableOfContents(toc) => (&[], Some(toc.title.as_str())),
        Block::Image(image) => (
            &[],
            image
                .presentation
                .caption
                .as_deref()
                .or(image.alt_text.as_deref()),
        ),
        _ => (&[], None),
    };
    inlines
        .iter()
        .take(64)
        .flat_map(|inline| inline.text.chars())
        .chain(label.into_iter().flat_map(str::chars))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentStats {
    pub word_count: usize,
    pub character_count: usize,
    pub block_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentWarning {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DocumentError {
    #[error("{field} must not be empty")]
    EmptyField { field: &'static str },
    #[error("section index {section_index} is out of bounds")]
    SectionOutOfBounds { section_index: usize },
    #[error("block index {block_index} is out of bounds")]
    BlockOutOfBounds { block_index: usize },
    #[error("invalid table of contents: {reason}")]
    InvalidTableOfContents { reason: &'static str },
    #[error("nothing to undo")]
    NothingToUndo,
    #[error("nothing to redo")]
    NothingToRedo,
    #[error("invalid page setup: {reason}")]
    InvalidPageSetup { reason: &'static str },
    #[error("page region {region:?} is read-only")]
    ReadOnlyPageRegion { region: PageRegionKind },
    #[error("invalid comment id")]
    InvalidCommentId,
    #[error("comment body must not be empty")]
    EmptyCommentBody,
    #[error("comment body is too long; maximum is {max} characters")]
    CommentBodyTooLong { max: usize },
    #[error("comment author is too long; maximum is {max} characters")]
    CommentAuthorTooLong { max: usize },
    #[error("comment {id} already exists")]
    CommentAlreadyExists { id: String },
    #[error("comment {id} was not found")]
    CommentNotFound { id: String },
    #[error("comment {id} has no selected text anchor")]
    CommentNotAnchored { id: String },
    #[error("invalid note id")]
    InvalidNoteId,
    #[error("invalid note label")]
    InvalidNoteLabel,
    #[error("note body must not be empty")]
    EmptyNoteBody,
    #[error("note body is too long; maximum is {max} characters")]
    NoteBodyTooLong { max: usize },
    #[error("note {id} already exists")]
    NoteAlreadyExists { id: String },
    #[error("note {id} was not found")]
    NoteNotFound { id: String },
    #[error("note {id} has no text reference")]
    NoteNotReferenced { id: String },
    #[error("document has too many notes; maximum is {max}")]
    TooManyNotes { max: usize },
    #[error("inline index {inline_index} is out of bounds")]
    InlineOutOfBounds { inline_index: usize },
    #[error("{block_type} blocks do not support note insertion")]
    UnsupportedBlockForNote { block_type: &'static str },
    #[error("invalid tracked change id")]
    InvalidTrackedChangeId,
    #[error("tracked change {id} was not found")]
    TrackedChangeNotFound { id: String },
    #[error("could not resolve a recorded paragraph break: {reason}")]
    InvalidTrackedParagraphBreak { reason: &'static str },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrackedChangeResolution {
    Accept,
    Reject,
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn validate_non_empty(field: &'static str, value: &str) -> Result<(), DocumentError> {
    if value.trim().is_empty() {
        Err(DocumentError::EmptyField { field })
    } else {
        Ok(())
    }
}

fn count_words(text: &str) -> usize {
    let mut count = 0;
    let mut in_word_run = false;
    // Keep in sync with the desktop selection count. NFC makes decomposed syllables equivalent.
    for ch in text.nfc() {
        if is_thai_combining_mark(ch) {
            continue;
        }
        if is_unspaced_script_word_char(ch) {
            count += 1;
            in_word_run = false;
        } else if ch.is_whitespace() {
            in_word_run = false;
        } else if !in_word_run {
            count += 1;
            in_word_run = true;
        }
    }
    count
}

fn is_unspaced_script_word_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{1100}'..='\u{11FF}'
            | '\u{3040}'..='\u{309F}'
            | '\u{30A0}'..='\u{30FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
    ) || is_thai_base_char(ch)
}

fn is_thai_base_char(ch: char) -> bool {
    ('\u{0E00}'..='\u{0E7F}').contains(&ch) && !is_thai_combining_mark(ch)
}

fn is_thai_combining_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{0E31}' | '\u{0E34}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}'
    )
}

fn sanitize_model_text(text: &str) -> String {
    if !text.chars().any(is_disallowed_model_text_char) {
        return text.to_string();
    }
    text.chars()
        .filter(|ch| !is_disallowed_model_text_char(*ch))
        .collect()
}

fn is_disallowed_model_text_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{0}'..='\u{8}'
            | '\u{B}'..='\u{C}'
            | '\u{E}'..='\u{1F}'
            | '\u{7F}'
            | '\u{FFFE}'
            | '\u{FFFF}'
    )
}

pub fn sanitize_bookmark_id(value: &str) -> Option<String> {
    let trimmed = value.trim();
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() || trimmed.len() > 64 {
        return None;
    }
    if chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_') {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn build_table_of_contents(
    section: &mut Section,
    safe_bookmark_counts: &BTreeMap<String, usize>,
) -> TableOfContents {
    let mut reserved_ids = safe_bookmark_counts
        .keys()
        .cloned()
        .collect::<BTreeSet<_>>();
    let mut entries = Vec::new();

    for block in &mut section.blocks {
        let Block::Heading(heading) = block else {
            continue;
        };
        let Some(text) = table_of_contents_heading_text(heading) else {
            continue;
        };
        let target_bookmark_id =
            table_of_contents_bookmark(heading, &text, safe_bookmark_counts, &mut reserved_ids);
        heading.bookmark_id = Some(target_bookmark_id.clone());
        entries.push(TableOfContentsEntry {
            level: heading.level,
            text,
            target_bookmark_id,
        });
        if entries.len() == MAX_TABLE_OF_CONTENTS_ENTRIES {
            break;
        }
    }

    TableOfContents::new(entries)
}

fn edit_table_of_contents(
    section: &mut Section,
    block_index: usize,
    title: String,
    edits: Vec<TableOfContentsEntryEdit>,
    safe_bookmark_counts: &BTreeMap<String, usize>,
) -> Result<(), DocumentError> {
    require_table_of_contents(section, block_index)?;
    let title = validate_table_of_contents_text(
        &title,
        MAX_TABLE_OF_CONTENTS_TITLE_CHARS,
        "title must contain 1 to 120 printable characters",
    )?;
    if edits.len() > MAX_TABLE_OF_CONTENTS_ENTRIES {
        return Err(DocumentError::InvalidTableOfContents {
            reason: "too many entries",
        });
    }

    let mut reserved_ids = safe_bookmark_counts.keys().cloned().collect();
    let mut targets = BTreeSet::new();
    let mut entries = Vec::with_capacity(edits.len());
    // Validate all rows and reserve their bookmarks before changing any blocks.
    for edit in edits {
        if !(1..=3).contains(&edit.level) {
            return Err(DocumentError::InvalidTableOfContents {
                reason: "entry level must be 1, 2 or 3",
            });
        }
        let text = validate_table_of_contents_text(
            &edit.text,
            MAX_TABLE_OF_CONTENTS_ENTRY_TEXT_CHARS,
            "entry text must contain 1 to 240 printable characters",
        )?;
        let target =
            section
                .blocks
                .get(edit.target_block_index)
                .ok_or(DocumentError::BlockOutOfBounds {
                    block_index: edit.target_block_index,
                })?;
        let Block::Heading(heading) = target else {
            return Err(DocumentError::InvalidTableOfContents {
                reason: "entry target must be a heading",
            });
        };
        let heading_text = table_of_contents_heading_text(heading).ok_or(
            DocumentError::InvalidTableOfContents {
                reason: "entry target must be a visible level 1, 2 or 3 heading",
            },
        )?;
        if !targets.insert(edit.target_block_index) {
            return Err(DocumentError::InvalidTableOfContents {
                reason: "multiple entries target the same heading",
            });
        }
        let target_bookmark_id = table_of_contents_bookmark(
            heading,
            &heading_text,
            safe_bookmark_counts,
            &mut reserved_ids,
        );
        entries.push((
            edit.target_block_index,
            TableOfContentsEntry {
                level: edit.level,
                text,
                target_bookmark_id,
            },
        ));
    }
    let entries = entries
        .into_iter()
        .map(|(index, entry)| {
            if let Block::Heading(heading) = &mut section.blocks[index] {
                heading.bookmark_id = Some(entry.target_bookmark_id.clone());
            }
            entry
        })
        .collect();
    section.blocks[block_index] = Block::TableOfContents(TableOfContents { title, entries });
    Ok(())
}

fn require_table_of_contents(section: &Section, block_index: usize) -> Result<(), DocumentError> {
    match section.blocks.get(block_index) {
        Some(Block::TableOfContents(_)) => Ok(()),
        Some(_) => Err(DocumentError::InvalidTableOfContents {
            reason: "block is not a table of contents",
        }),
        None => Err(DocumentError::BlockOutOfBounds { block_index }),
    }
}

fn table_of_contents_bookmark(
    heading: &Heading,
    text: &str,
    safe_bookmark_counts: &BTreeMap<String, usize>,
    reserved_ids: &mut BTreeSet<String>,
) -> String {
    heading
        .bookmark_id
        .as_deref()
        .and_then(sanitize_bookmark_id)
        .filter(|id| safe_bookmark_counts.get(id) == Some(&1))
        .unwrap_or_else(|| unique_toc_bookmark_id(text, reserved_ids))
}

fn table_of_contents_heading_text(heading: &Heading) -> Option<String> {
    if !(1..=3).contains(&heading.level) {
        return None;
    }
    let mut text = String::new();
    for inline in &heading.inlines {
        if !inline
            .tracked_change
            .as_ref()
            .is_some_and(|change| change.kind == TrackedChangeKind::Deletion)
        {
            inline.push_text(&mut text);
        }
    }
    let label = text
        .chars()
        .filter_map(|ch| match ch {
            '\t' | '\r' | '\n' => Some(' '),
            ch if is_table_of_contents_text_char(ch) => Some(ch),
            _ => None,
        })
        .skip_while(|ch| ch.is_whitespace())
        .take(MAX_TABLE_OF_CONTENTS_ENTRY_TEXT_CHARS)
        .collect::<String>();
    let label = label.trim_end();
    (!label.is_empty()).then(|| label.to_string())
}

fn is_table_of_contents_text_char(ch: char) -> bool {
    !ch.is_control() && !is_disallowed_model_text_char(ch)
}

fn validate_table_of_contents_text(
    value: &str,
    max_chars: usize,
    reason: &'static str,
) -> Result<String, DocumentError> {
    let value = value.trim();
    if value.is_empty()
        || value.chars().take(max_chars + 1).count() > max_chars
        || !value.chars().all(is_table_of_contents_text_char)
    {
        return Err(DocumentError::InvalidTableOfContents { reason });
    }
    Ok(value.to_string())
}

fn sanitized_table_of_contents_title(value: &str) -> Option<String> {
    let title = value
        .chars()
        .filter(|ch| is_table_of_contents_text_char(*ch))
        .take(MAX_TABLE_OF_CONTENTS_TITLE_CHARS)
        .collect::<String>();
    let trimmed = title.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn unique_toc_bookmark_id(text: &str, reserved_ids: &mut BTreeSet<String>) -> String {
    let slug = bookmark_slug(text);
    let mut base = format!("toc-{slug}");
    if base.len() > 56 {
        base.truncate(56);
        while base.ends_with('-') {
            base.pop();
        }
    }
    if base == "toc" || sanitize_bookmark_id(&base).is_none() {
        base = "toc-heading".to_string();
    }

    let mut counter = 1_usize;
    loop {
        let candidate = if counter == 1 {
            base.clone()
        } else {
            let suffix = format!("-{counter}");
            let max_base_len = 64_usize.saturating_sub(suffix.len());
            let mut trimmed = base.clone();
            if trimmed.len() > max_base_len {
                trimmed.truncate(max_base_len);
                while trimmed.ends_with('-') {
                    trimmed.pop();
                }
            }
            format!("{trimmed}{suffix}")
        };
        if sanitize_bookmark_id(&candidate).is_some() && reserved_ids.insert(candidate.clone()) {
            return candidate;
        }
        counter += 1;
    }
}

fn bookmark_slug(text: &str) -> String {
    let mut slug = String::new();
    let mut previous_dash = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            previous_dash = false;
        } else if !previous_dash && !slug.is_empty() {
            slug.push('-');
            previous_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() {
        "heading".to_string()
    } else {
        slug
    }
}

fn collect_safe_bookmark_id_counts(sections: &[Section]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for section in sections {
        collect_safe_bookmark_id_counts_from_blocks(&section.blocks, &mut counts, 0);
    }
    counts
}

fn collect_safe_bookmark_id_counts_from_blocks(
    blocks: &[Block],
    counts: &mut BTreeMap<String, usize>,
    depth: usize,
) {
    if depth > MAX_BLOCK_DEPTH {
        return;
    }
    for block in blocks {
        match block {
            Block::Paragraph(paragraph) => {
                if let Some(id) = paragraph
                    .bookmark_id
                    .as_deref()
                    .and_then(sanitize_bookmark_id)
                {
                    *counts.entry(id).or_insert(0) += 1;
                }
            }
            Block::Heading(heading) => {
                if let Some(id) = heading
                    .bookmark_id
                    .as_deref()
                    .and_then(sanitize_bookmark_id)
                {
                    *counts.entry(id).or_insert(0) += 1;
                }
            }
            Block::TableOfContents(_) | Block::Image(_) | Block::PageBreak => {}
            Block::List(list) => {
                for item in &list.items {
                    collect_safe_bookmark_id_counts_from_blocks(&item.blocks, counts, depth + 1);
                }
            }
            Block::Table(table) => {
                for row in &table.rows {
                    for cell in &row.cells {
                        collect_safe_bookmark_id_counts_from_blocks(
                            &cell.blocks,
                            counts,
                            depth + 1,
                        );
                    }
                }
            }
        }
    }
}

pub fn validate_comment_id(value: &str) -> Result<String, DocumentError> {
    let trimmed = value.trim();
    let Some(suffix) = trimmed.strip_prefix("cmt-") else {
        return Err(DocumentError::InvalidCommentId);
    };
    if trimmed.len() > MAX_COMMENT_ID_LEN || suffix.is_empty() {
        return Err(DocumentError::InvalidCommentId);
    }
    if suffix
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        Ok(trimmed.to_string())
    } else {
        Err(DocumentError::InvalidCommentId)
    }
}

pub fn validate_tracked_change_id(value: &str) -> Result<String, DocumentError> {
    let trimmed = value.trim();
    let Some(suffix) = trimmed.strip_prefix("chg-") else {
        return Err(DocumentError::InvalidTrackedChangeId);
    };
    if trimmed.len() > MAX_TRACKED_CHANGE_ID_LEN || suffix.is_empty() {
        return Err(DocumentError::InvalidTrackedChangeId);
    }
    if suffix
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        Ok(trimmed.to_string())
    } else {
        Err(DocumentError::InvalidTrackedChangeId)
    }
}

pub fn validate_comment_body(value: &str) -> Result<String, DocumentError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(DocumentError::EmptyCommentBody);
    }
    if trimmed.chars().count() > MAX_COMMENT_BODY_CHARS {
        return Err(DocumentError::CommentBodyTooLong {
            max: MAX_COMMENT_BODY_CHARS,
        });
    }
    Ok(trimmed.to_string())
}

pub fn validate_note_id(value: &str) -> Result<String, DocumentError> {
    let trimmed = value.trim();
    let Some(suffix) = trimmed.strip_prefix("note-") else {
        return Err(DocumentError::InvalidNoteId);
    };
    if trimmed.len() > MAX_NOTE_ID_LEN || suffix.is_empty() {
        return Err(DocumentError::InvalidNoteId);
    }
    if suffix
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        Ok(trimmed.to_string())
    } else {
        Err(DocumentError::InvalidNoteId)
    }
}

pub fn validate_note_body(value: &str) -> Result<String, DocumentError> {
    let sanitized = value
        .chars()
        .filter(|ch| !ch.is_control() || *ch == '\n' || *ch == '\t')
        .collect::<String>();
    let trimmed = sanitized.trim();
    if trimmed.is_empty() {
        return Err(DocumentError::EmptyNoteBody);
    }
    if trimmed.chars().count() > MAX_NOTE_BODY_CHARS {
        return Err(DocumentError::NoteBodyTooLong {
            max: MAX_NOTE_BODY_CHARS,
        });
    }
    Ok(trimmed.to_string())
}

pub fn validate_note_label(value: &str) -> Result<String, DocumentError> {
    let sanitized = value
        .chars()
        .filter(|ch| !ch.is_control())
        .collect::<String>();
    let trimmed = sanitized.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_NOTE_LABEL_CHARS {
        return Err(DocumentError::InvalidNoteLabel);
    }
    Ok(trimmed.to_string())
}

pub fn validate_note_reference(
    reference: &InlineNoteReference,
) -> Result<InlineNoteReference, DocumentError> {
    Ok(InlineNoteReference {
        id: validate_note_id(&reference.id)?,
        kind: reference.kind,
        label: validate_note_label(&reference.label)?,
    })
}

pub fn normalize_comment_author(value: Option<&str>) -> Result<String, DocumentError> {
    let sanitized = value
        .unwrap_or(DEFAULT_COMMENT_AUTHOR)
        .chars()
        .filter(|ch| !ch.is_control())
        .collect::<String>();
    let trimmed = sanitized.trim();
    let author = if trimmed.is_empty() {
        DEFAULT_COMMENT_AUTHOR
    } else {
        trimmed
    };
    if author.chars().count() > MAX_COMMENT_AUTHOR_CHARS {
        return Err(DocumentError::CommentAuthorTooLong {
            max: MAX_COMMENT_AUTHOR_CHARS,
        });
    }
    Ok(author.to_string())
}

fn normalize_comment_anchors_in_block(block: &mut Block, depth: usize) {
    if depth > MAX_BLOCK_DEPTH {
        return;
    }
    match block {
        Block::Paragraph(paragraph) => normalize_inline_metadata(&mut paragraph.inlines),
        Block::Heading(heading) => normalize_inline_metadata(&mut heading.inlines),
        Block::TableOfContents(_) => {}
        Block::List(list) => {
            for item in &mut list.items {
                for block in &mut item.blocks {
                    normalize_comment_anchors_in_block(block, depth + 1);
                }
            }
        }
        Block::Table(table) => {
            for row in &mut table.rows {
                for cell in &mut row.cells {
                    for block in &mut cell.blocks {
                        normalize_comment_anchors_in_block(block, depth + 1);
                    }
                }
            }
        }
        Block::Image(_) | Block::PageBreak => {}
    }
}

fn normalize_inline_metadata(inlines: &mut [Inline]) {
    for inline in inlines {
        let mut seen = BTreeSet::new();
        inline
            .comment_ids
            .retain(|id| validate_comment_id(id).is_ok() && seen.insert(id.clone()));
        inline.note_reference = inline
            .note_reference
            .as_ref()
            .and_then(|reference| validate_note_reference(reference).ok());
        if let Some(reference) = inline.note_reference.as_ref() {
            inline.text = reference.label.clone();
        }
        if let Some(change) = inline.tracked_change.as_mut() {
            if validate_tracked_change_id(&change.id).is_err() {
                inline.tracked_change = None;
                continue;
            }
            change.author = normalize_comment_author(Some(&change.author))
                .unwrap_or_else(|_| DEFAULT_TRACKED_CHANGE_AUTHOR.to_string());
        }
    }
}

fn sanitize_block_model_text(block: &mut Block, depth: usize) {
    if depth > MAX_BLOCK_DEPTH {
        return;
    }
    match block {
        Block::Paragraph(paragraph) => sanitize_inline_model_text(&mut paragraph.inlines),
        Block::Heading(heading) => sanitize_inline_model_text(&mut heading.inlines),
        Block::TableOfContents(table_of_contents) => {
            table_of_contents.title = sanitize_model_text(&table_of_contents.title);
            for entry in &mut table_of_contents.entries {
                entry.text = sanitize_model_text(&entry.text);
            }
        }
        Block::List(list) => {
            for item in &mut list.items {
                for block in &mut item.blocks {
                    sanitize_block_model_text(block, depth + 1);
                }
            }
        }
        Block::Table(table) => {
            for row in &mut table.rows {
                for cell in &mut row.cells {
                    for block in &mut cell.blocks {
                        sanitize_block_model_text(block, depth + 1);
                    }
                }
            }
        }
        Block::Image(image) => {
            if let Some(alt_text) = &mut image.alt_text {
                *alt_text = sanitize_model_text(alt_text);
            }
            if let Some(caption) = &mut image.presentation.caption {
                *caption = sanitize_model_text(caption);
            }
        }
        Block::PageBreak => {}
    }
}

fn sanitize_page_region_block_model_text(block: &mut PageRegionBlock) {
    match block {
        PageRegionBlock::Paragraph(paragraph) => sanitize_inline_model_text(&mut paragraph.inlines),
    }
}

fn sanitize_inline_model_text(inlines: &mut Vec<Inline>) {
    inlines.retain_mut(|inline| {
        if inline.text.is_empty() {
            return true;
        }
        inline.text.retain(|ch| !is_disallowed_model_text_char(ch));
        !inline.text.is_empty()
            || inline.note_reference.is_some()
            || inline.field.is_some()
            || inline.tracked_change.is_some()
            || !inline.comment_ids.is_empty()
    });
}

fn resolve_tracked_changes_in_blocks(
    blocks: &mut [Block],
    change_id: Option<&str>,
    resolution: TrackedChangeResolution,
    depth: usize,
) -> bool {
    if depth > MAX_BLOCK_DEPTH {
        return false;
    }
    let mut changed = false;
    for block in blocks {
        match block {
            Block::Paragraph(paragraph) => {
                changed |= resolve_tracked_changes_in_inlines(
                    &mut paragraph.inlines,
                    change_id,
                    resolution,
                );
            }
            Block::Heading(heading) => {
                changed |=
                    resolve_tracked_changes_in_inlines(&mut heading.inlines, change_id, resolution);
            }
            Block::TableOfContents(_) => {}
            Block::List(list) => {
                for item in &mut list.items {
                    changed |= resolve_tracked_changes_in_blocks(
                        &mut item.blocks,
                        change_id,
                        resolution,
                        depth + 1,
                    );
                }
            }
            Block::Table(table) => {
                for row in &mut table.rows {
                    for cell in &mut row.cells {
                        changed |= resolve_tracked_changes_in_blocks(
                            &mut cell.blocks,
                            change_id,
                            resolution,
                            depth + 1,
                        );
                    }
                }
            }
            Block::Image(_) | Block::PageBreak => {}
        }
    }
    changed
}

fn resolve_tracked_changes_in_inlines(
    inlines: &mut Vec<Inline>,
    change_id: Option<&str>,
    resolution: TrackedChangeResolution,
) -> bool {
    let mut changed = false;
    let mut next = Vec::with_capacity(inlines.len());
    for mut inline in std::mem::take(inlines) {
        let Some(change) = inline.tracked_change.as_ref() else {
            next.push(inline);
            continue;
        };
        if change_id.is_some_and(|id| change.id != id) {
            next.push(inline);
            continue;
        }

        changed = true;
        let remove = inline.paragraph_break_change().is_some()
            || matches!(
                (resolution, change.kind),
                (TrackedChangeResolution::Accept, TrackedChangeKind::Deletion)
                    | (
                        TrackedChangeResolution::Reject,
                        TrackedChangeKind::Insertion
                    )
            );
        if !remove {
            inline.tracked_change = None;
            next.push(inline);
        }
    }
    *inlines = next;
    changed
}

fn remove_comment_anchors_from_blocks(blocks: &mut [Block], comment_id: &str, depth: usize) {
    if depth > MAX_BLOCK_DEPTH {
        return;
    }
    for block in blocks {
        match block {
            Block::Paragraph(paragraph) => {
                remove_comment_anchors_from_inlines(&mut paragraph.inlines, comment_id)
            }
            Block::Heading(heading) => {
                remove_comment_anchors_from_inlines(&mut heading.inlines, comment_id)
            }
            Block::TableOfContents(_) => {}
            Block::List(list) => {
                for item in &mut list.items {
                    remove_comment_anchors_from_blocks(&mut item.blocks, comment_id, depth + 1);
                }
            }
            Block::Table(table) => {
                for row in &mut table.rows {
                    for cell in &mut row.cells {
                        remove_comment_anchors_from_blocks(&mut cell.blocks, comment_id, depth + 1);
                    }
                }
            }
            Block::Image(_) | Block::PageBreak => {}
        }
    }
}

fn remove_comment_anchors_from_inlines(inlines: &mut [Inline], comment_id: &str) {
    for inline in inlines {
        inline.comment_ids.retain(|id| id != comment_id);
    }
}

fn remove_note_references_from_blocks(blocks: &mut [Block], note_id: &str, depth: usize) {
    if depth > MAX_BLOCK_DEPTH {
        return;
    }
    for block in blocks {
        match block {
            Block::Paragraph(paragraph) => {
                remove_note_references_from_inlines(&mut paragraph.inlines, note_id)
            }
            Block::Heading(heading) => {
                remove_note_references_from_inlines(&mut heading.inlines, note_id)
            }
            Block::TableOfContents(_) => {}
            Block::List(list) => {
                for item in &mut list.items {
                    remove_note_references_from_blocks(&mut item.blocks, note_id, depth + 1);
                }
            }
            Block::Table(table) => {
                for row in &mut table.rows {
                    for cell in &mut row.cells {
                        remove_note_references_from_blocks(&mut cell.blocks, note_id, depth + 1);
                    }
                }
            }
            Block::Image(_) | Block::PageBreak => {}
        }
    }
}

fn remove_note_references_from_inlines(inlines: &mut Vec<Inline>, note_id: &str) {
    inlines.retain(|inline| {
        inline
            .note_reference
            .as_ref()
            .is_none_or(|reference| reference.id != note_id)
    });
}

fn collect_comment_anchor_ids(sections: &[Section]) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for section in sections {
        collect_comment_anchor_ids_from_blocks(&section.blocks, &mut ids, 0);
    }
    ids
}

fn collect_comment_anchor_ids_from_blocks(
    blocks: &[Block],
    ids: &mut BTreeSet<String>,
    depth: usize,
) {
    if depth > MAX_BLOCK_DEPTH {
        return;
    }
    for block in blocks {
        match block {
            Block::Paragraph(paragraph) => {
                collect_comment_anchor_ids_from_inlines(&paragraph.inlines, ids)
            }
            Block::Heading(heading) => {
                collect_comment_anchor_ids_from_inlines(&heading.inlines, ids)
            }
            Block::TableOfContents(_) => {}
            Block::List(list) => {
                for item in &list.items {
                    collect_comment_anchor_ids_from_blocks(&item.blocks, ids, depth + 1);
                }
            }
            Block::Table(table) => {
                for row in &table.rows {
                    for cell in &row.cells {
                        collect_comment_anchor_ids_from_blocks(&cell.blocks, ids, depth + 1);
                    }
                }
            }
            Block::Image(_) | Block::PageBreak => {}
        }
    }
}

fn collect_comment_anchor_ids_from_inlines(inlines: &[Inline], ids: &mut BTreeSet<String>) {
    for inline in inlines {
        for id in &inline.comment_ids {
            if validate_comment_id(id).is_ok() {
                ids.insert(id.clone());
            }
        }
    }
}

fn note_is_referenced_with_kind(sections: &[Section], id: &str, kind: NoteKind) -> bool {
    collect_ordered_note_references(sections)
        .into_iter()
        .any(|reference| reference.id == id && reference.kind == kind)
}

pub fn collect_ordered_note_references(sections: &[Section]) -> Vec<InlineNoteReference> {
    let mut references = Vec::new();
    let mut seen = BTreeSet::new();
    for section in sections {
        collect_note_references_from_blocks(&section.blocks, &mut references, &mut seen, 0);
    }
    references
}

fn collect_note_references_from_blocks(
    blocks: &[Block],
    references: &mut Vec<InlineNoteReference>,
    seen: &mut BTreeSet<String>,
    depth: usize,
) {
    if depth > MAX_BLOCK_DEPTH {
        return;
    }
    for block in blocks {
        match block {
            Block::Paragraph(paragraph) => {
                collect_note_references_from_inlines(&paragraph.inlines, references, seen)
            }
            Block::Heading(heading) => {
                collect_note_references_from_inlines(&heading.inlines, references, seen)
            }
            Block::TableOfContents(_) => {}
            Block::List(list) => {
                for item in &list.items {
                    collect_note_references_from_blocks(&item.blocks, references, seen, depth + 1);
                }
            }
            Block::Table(table) => {
                for row in &table.rows {
                    for cell in &row.cells {
                        collect_note_references_from_blocks(
                            &cell.blocks,
                            references,
                            seen,
                            depth + 1,
                        );
                    }
                }
            }
            Block::Image(_) | Block::PageBreak => {}
        }
    }
}

fn collect_note_references_from_inlines(
    inlines: &[Inline],
    references: &mut Vec<InlineNoteReference>,
    seen: &mut BTreeSet<String>,
) {
    for inline in inlines {
        let Some(reference) = inline
            .note_reference
            .as_ref()
            .and_then(|reference| validate_note_reference(reference).ok())
        else {
            continue;
        };
        if seen.insert(reference.id.clone()) {
            references.push(reference);
        }
    }
}

pub fn default_style_registry() -> BTreeMap<StyleId, Style> {
    let mut styles = BTreeMap::new();
    insert_style(&mut styles, "body", "Normal", StyleKind::Paragraph);
    insert_style(&mut styles, "title", "Title", StyleKind::Paragraph);
    insert_style(&mut styles, "subtitle", "Subtitle", StyleKind::Paragraph);
    insert_style(&mut styles, "heading-1", "Heading 1", StyleKind::Paragraph);
    insert_style(&mut styles, "heading-2", "Heading 2", StyleKind::Paragraph);
    insert_style(&mut styles, "heading-3", "Heading 3", StyleKind::Paragraph);
    insert_style(&mut styles, "quote", "Quote", StyleKind::Paragraph);
    insert_style(&mut styles, "code", "Code", StyleKind::Paragraph);
    insert_style(&mut styles, "caption", "Caption", StyleKind::Paragraph);
    insert_style(&mut styles, "emphasis", "Emphasis", StyleKind::Character);
    insert_style(&mut styles, "strong", "Strong", StyleKind::Character);
    insert_style(&mut styles, "link", "Link", StyleKind::Character);
    insert_style(&mut styles, "highlight", "Highlight", StyleKind::Character);
    insert_style(&mut styles, "default-page", "Default Page", StyleKind::Page);
    insert_style(&mut styles, "first-page", "First Page", StyleKind::Page);
    insert_style(&mut styles, "landscape", "Landscape", StyleKind::Page);
    insert_style(&mut styles, "letterhead", "Letterhead", StyleKind::Page);
    styles
}

fn default_styles() -> BTreeMap<StyleId, Style> {
    default_style_registry()
}

fn insert_style(
    styles: &mut BTreeMap<StyleId, Style>,
    id: &'static str,
    name: &'static str,
    kind: StyleKind,
) {
    let id = StyleId::from(id);
    styles.insert(
        id.clone(),
        Style {
            id,
            name: name.to_string(),
            kind,
            parent: None,
            properties: StyleProperties::default(),
        },
    );
}

fn default_list_definitions() -> BTreeMap<String, ListDefinition> {
    BTreeMap::from([
        (
            "900w-unordered".to_string(),
            ListDefinition {
                ordered: false,
                marker: Some("bullet".to_string()),
            },
        ),
        (
            "900w-ordered".to_string(),
            ListDefinition {
                ordered: true,
                marker: Some("decimal".to_string()),
            },
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_json_timestamp_keeps_its_instant_and_nanoseconds() {
        let legacy = serde_json::json!({
            "title": "Legacy draft",
            "subject": null,
            "keywords": [],
            "created_at": "2026-06-25T13:30:45.123456789+01:30",
            "modified_at": "2026-06-25T00:30:00+01:30",
            "generator": "900Word"
        });
        let meta: DocumentMeta = serde_json::from_value(legacy).expect("legacy meta should load");
        assert_eq!(meta.modified_date().to_string(), "2026-06-24");
        let serialized = serde_json::to_value(meta).expect("meta should serialize");
        assert_eq!(serialized["created_at"], "2026-06-25T12:00:45.123456789Z");
        assert_eq!(serialized["modified_at"], "2026-06-24T23:00:00Z");
    }

    fn text_table_cell(text: &str) -> TableCell {
        TableCell {
            presentation: Default::default(),
            blocks: vec![Block::Paragraph(Paragraph {
                bookmark_id: None,
                style: StyleId::from("body"),
                format: Default::default(),
                inlines: vec![Inline::text(text)],
            })],
        }
    }

    #[test]
    fn date_fields_keep_explicit_numeric_patterns_and_stable_wire_names() {
        let leap_day = Date::new(2004, 2, 29).unwrap();
        let epoch = Date::new(1970, 1, 1).unwrap();
        for (field, name, pattern, expected) in [
            (PageField::Date, "date", None, "2004-02-29"),
            (
                PageField::DateMdyShort,
                "date_mdy_short",
                Some("M/d/yy"),
                "2/29/04",
            ),
            (
                PageField::DateMdy,
                "date_mdy",
                Some("MM/dd/yyyy"),
                "02/29/2004",
            ),
            (
                PageField::DateDmy,
                "date_dmy",
                Some("dd/MM/yyyy"),
                "29/02/2004",
            ),
            (
                PageField::DateIso,
                "date_iso",
                Some("yyyy-MM-dd"),
                "2004-02-29",
            ),
        ] {
            let value = serde_json::to_value(field).unwrap();
            assert_eq!(value, name);
            assert_eq!(serde_json::from_value::<PageField>(value).unwrap(), field);
            assert_eq!(field.display_text(leap_day), expected);
            assert_eq!(field.fallback_text(), field.display_text(epoch));
            assert_eq!(field.date_pattern(), pattern);
            if let Some(pattern) = pattern {
                assert_eq!(PageField::from_date_pattern(pattern), Some(field));
            }
        }
        assert_eq!(
            PageField::DateMdyShort.display_text(Date::new(2000, 1, 3).unwrap()),
            "1/3/00"
        );
        for unknown in ["", "date", "mm/dd/yyyy", "M/d/yy ", "yyyy-MM-dd HH:mm"] {
            assert_eq!(PageField::from_date_pattern(unknown), None);
        }
    }

    #[test]
    fn office_extents_fit_the_longer_axis_without_stretching() {
        assert_eq!(
            scaled_image_extents_emu(Some((960, 540)), 200),
            (1_828_800, 1_028_700)
        );
        assert_eq!(
            scaled_image_extents_emu(Some((480, 720)), 175),
            (1_066_800, 1_600_200)
        );
        for dimensions in [None, Some((0, 27)), Some((42, 0)), Some((300, 300))] {
            assert_eq!(
                scaled_image_extents_emu(dimensions, 125),
                (1_143_000, 1_143_000)
            );
        }
        assert_eq!(
            scaled_image_extents_emu(Some((1, u32::MAX)), 0),
            (1, 228_600)
        );
        assert_eq!(
            scaled_image_extents_emu(Some((u32::MAX, 1)), u16::MAX),
            (1_828_800, 1)
        );
    }

    #[test]
    fn jpeg_dimensions_accepts_marker_fill_and_rejects_truncation() {
        let frame = [
            0xC0, 0x00, 0x0B, 0x08, 0x00, 0x0C, 0x00, 0x10, 0x01, 0x01, 0x11, 0x00,
        ];
        let app = [0xE0, 0x00, 0x04, 0xFF, 0xC0];
        for fill in [&[0xFF][..], &[0xFF, 0xFF, 0xFF][..]] {
            let bytes = [&[0xFF, 0xD8], fill, &app, fill, &frame].concat();
            assert_eq!(jpeg_dimensions(&bytes), Some((16, 12)));
            for end in 0..bytes.len() {
                assert_eq!(jpeg_dimensions(&bytes[..end]), None);
            }
        }

        let mut malformed = [&[0xFF, 0xD8, 0xFF][..], &frame].concat();
        malformed[5] = 0x0A;
        assert_eq!(jpeg_dimensions(&malformed), None);

        let after_end = [&[0xFF, 0xD8, 0xFF, 0xD9, 0xFF][..], &frame].concat();
        assert_eq!(jpeg_dimensions(&after_end), None);
    }

    #[test]
    fn new_document_starts_with_empty_body_paragraph() {
        let document = Document::new_untitled();

        assert_eq!(document.stats().word_count, 0);
        assert_eq!(document.stats().character_count, 0);
        assert_eq!(document.stats().block_count, 1);
    }

    #[test]
    fn new_document_does_not_create_bookmark_ids_by_default() {
        let document = Document::new_untitled();
        let Block::Paragraph(paragraph) = &document.sections[0].blocks[0] else {
            panic!("default block should be a paragraph");
        };

        assert_eq!(paragraph.bookmark_id, None);
    }

    #[test]
    fn table_cell_presentation_defaults_are_backward_compatible() {
        let default_cell = TableCell {
            presentation: TableCellPresentation::default(),
            blocks: Vec::new(),
        };
        assert!(default_cell.presentation.is_default());
        assert_eq!(default_cell.presentation.border, TableCellBorder::Visible);

        let styled = TableCellPresentation {
            background_color: Some("#f1f5f9".to_string()),
            text_alignment: Some(ParagraphAlignment::Right),
            border: TableCellBorder::Hidden,
        };
        assert!(!styled.is_default());
        assert_eq!(
            sanitize_table_cell_background_color(" #F1F5F9 ").as_deref(),
            Some("#f1f5f9")
        );
        assert_eq!(sanitize_table_cell_background_color("red"), None);
    }

    #[test]
    fn table_column_widths_are_bounded_and_backward_compatible() {
        let parsed: Table =
            serde_json::from_str(r#"{"rows":[]}"#).expect("missing widths should deserialize");
        assert!(parsed.column_widths.is_empty());
        let serialized = serde_json::to_string(&parsed).expect("table should serialize");
        assert!(!serialized.contains("column_widths"));

        let table = Table {
            column_widths: vec![250, 750],
            rows: vec![TableRow {
                cells: vec![text_table_cell("A"), text_table_cell("B")],
            }],
        };
        assert_eq!(table.editable_column_count(), Some(2));
        assert_eq!(table.sanitized_column_widths(), Some(vec![250, 750]));

        assert_eq!(sanitize_table_column_widths(&[960, 40], 2), None);
        assert_eq!(sanitize_table_column_widths(&[250, 750, 0], 2), None);
        assert_eq!(
            sanitize_table_column_widths(&[333, 333, 334], 3),
            Some(vec![333, 333, 334])
        );
        assert_eq!(equal_table_column_widths(3), Some(vec![334, 333, 333]));

        let source_empty = Table {
            column_widths: vec![500, 500],
            rows: vec![TableRow {
                cells: vec![
                    TableCell {
                        presentation: Default::default(),
                        blocks: Vec::new(),
                    },
                    text_table_cell("B"),
                ],
            }],
        };
        assert_eq!(source_empty.sanitized_column_widths(), None);
    }

    #[test]
    fn table_of_contents_command_generates_safe_unique_heading_targets() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            Block::Paragraph(Paragraph {
                bookmark_id: Some("toc-overview".to_string()),
                style: StyleId::from("body"),
                format: Default::default(),
                inlines: vec![Inline::text("Existing bookmark")],
            }),
            Block::Heading(Heading {
                bookmark_id: None,
                level: 1,
                inlines: vec![Inline::text("Overview")],
            }),
            Block::Heading(Heading {
                bookmark_id: Some("../bad".to_string()),
                level: 2,
                inlines: vec![Inline::text("Details")],
            }),
            Block::Heading(Heading {
                bookmark_id: Some("bm-duplicate".to_string()),
                level: 3,
                inlines: vec![Inline::text("First duplicate")],
            }),
            Block::Heading(Heading {
                bookmark_id: Some("bm-duplicate".to_string()),
                level: 3,
                inlines: vec![Inline::text("Second duplicate")],
            }),
            Block::Heading(Heading {
                bookmark_id: None,
                level: 4,
                inlines: vec![Inline::text("Ignored deep heading")],
            }),
        ];

        document
            .apply_command(DocumentCommand::InsertOrUpdateTableOfContents {
                section_index: 0,
                block_index: 1,
            })
            .expect("toc command should apply");

        let Block::TableOfContents(table_of_contents) = &document.sections[0].blocks[1] else {
            panic!("toc should be inserted at requested block index");
        };
        assert_eq!(table_of_contents.title, "Contents");
        assert_eq!(
            table_of_contents
                .entries
                .iter()
                .map(|entry| (entry.level, entry.text.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (1, "Overview"),
                (2, "Details"),
                (3, "First duplicate"),
                (3, "Second duplicate")
            ]
        );

        let targets = table_of_contents
            .entries
            .iter()
            .map(|entry| entry.target_bookmark_id.clone())
            .collect::<Vec<_>>();
        let unique_targets = targets.iter().cloned().collect::<BTreeSet<_>>();
        assert_eq!(unique_targets.len(), targets.len());
        assert!(!targets.contains(&"toc-overview".to_string()));
        assert!(targets
            .iter()
            .all(|target| sanitize_bookmark_id(target).as_deref() == Some(target.as_str())));

        let heading_bookmarks = document.sections[0]
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Heading(heading) if (1..=3).contains(&heading.level) => {
                    heading.bookmark_id.clone()
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(heading_bookmarks, targets);

        let Block::Heading(heading) = &mut document.sections[0].blocks[2] else {
            panic!("first heading should remain after toc");
        };
        heading.inlines = vec![Inline::text("Overview revised")];
        document
            .apply_command(DocumentCommand::InsertOrUpdateTableOfContents {
                section_index: 0,
                block_index: 1,
            })
            .expect("toc update should apply");
        assert_eq!(
            document.sections[0]
                .blocks
                .iter()
                .filter(|block| matches!(block, Block::TableOfContents(_)))
                .count(),
            1
        );
        let Block::TableOfContents(table_of_contents) = &document.sections[0].blocks[1] else {
            panic!("toc should remain in place");
        };
        assert_eq!(table_of_contents.entries[0].text, "Overview revised");
    }

    #[test]
    fn table_of_contents_update_preserves_title_and_undo_redo_restores_state() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            Block::TableOfContents(TableOfContents {
                title: "Contenido".to_string(),
                entries: vec![TableOfContentsEntry {
                    level: 1,
                    text: "Intro".to_string(),
                    target_bookmark_id: "bm-intro".to_string(),
                }],
            }),
            Block::Heading(Heading {
                bookmark_id: Some("bm-intro".to_string()),
                level: 1,
                inlines: vec![Inline::text("Intro revised")],
            }),
        ];
        let before_update = document.clone();
        let mut undo = UndoStack::default();

        undo.apply(
            &mut document,
            DocumentCommand::InsertOrUpdateTableOfContents {
                section_index: 0,
                block_index: 0,
            },
        )
        .expect("toc update should apply");

        let Block::TableOfContents(table_of_contents) = &document.sections[0].blocks[0] else {
            panic!("first block should remain a toc");
        };
        assert_eq!(table_of_contents.title, "Contenido");
        assert_eq!(table_of_contents.entries[0].text, "Intro revised");

        undo.undo(&mut document)
            .expect("undo should restore previous toc");
        assert_eq!(document, before_update);

        undo.redo(&mut document)
            .expect("redo should restore updated toc");
        let Block::TableOfContents(table_of_contents) = &document.sections[0].blocks[0] else {
            panic!("first block should remain a toc after redo");
        };
        assert_eq!(table_of_contents.title, "Contenido");
        assert_eq!(table_of_contents.entries[0].text, "Intro revised");
    }

    #[test]
    fn table_of_contents_manual_edit_and_remove_preserve_links_through_undo_redo() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            Block::TableOfContents(TableOfContents::new(vec![
                TableOfContentsEntry {
                    level: 1,
                    text: "First heading".to_string(),
                    target_bookmark_id: "first".to_string(),
                },
                TableOfContentsEntry {
                    level: 2,
                    text: "Second heading".to_string(),
                    target_bookmark_id: "second".to_string(),
                },
            ])),
            toc_test_heading(1, Some("first"), "First heading"),
            toc_test_heading(2, Some("second"), "Second heading"),
            toc_test_heading(1, None, "A new heading"),
            Block::Paragraph(Paragraph {
                bookmark_id: Some("toc-a-new-heading".to_string()),
                style: StyleId::from("body"),
                format: ParagraphFormat::default(),
                inlines: vec![Inline::text("Reserved")],
            }),
        ];
        let original = document.clone();
        let mut undo = UndoStack::default();
        let edit: DocumentCommand = serde_json::from_value(serde_json::json!({
            "type": "update_table_of_contents",
            "section_index": 0,
            "block_index": 0,
            "title": " Report overview ",
            "entries": [
                { "level": 1, "text": " New label ", "target_block_index": 3 },
                { "level": 3, "text": "Second label", "target_block_index": 2 }
            ]
        }))
        .unwrap();
        assert!(undo
            .apply_commands(&mut document, vec![edit.clone()])
            .unwrap());
        assert!(!undo.apply_commands(&mut document, vec![edit]).unwrap());

        let Block::TableOfContents(contents) = &document.sections[0].blocks[0] else {
            panic!("expected edited contents");
        };
        assert_eq!(contents.title, "Report overview");
        assert_eq!(
            contents.entries,
            [
                TableOfContentsEntry {
                    level: 1,
                    text: "New label".to_string(),
                    target_bookmark_id: "toc-a-new-heading-2".to_string(),
                },
                TableOfContentsEntry {
                    level: 3,
                    text: "Second label".to_string(),
                    target_bookmark_id: "second".to_string(),
                },
            ]
        );
        assert_eq!(
            document.sections[0].blocks[3],
            toc_test_heading(1, Some("toc-a-new-heading-2"), "A new heading")
        );
        let edited = document.clone();
        undo.undo(&mut document).unwrap();
        assert_eq!(document, original);
        undo.redo(&mut document).unwrap();
        assert_eq!(document, edited);

        undo.apply(
            &mut document,
            DocumentCommand::RemoveTableOfContents {
                section_index: 0,
                block_index: 0,
            },
        )
        .unwrap();
        assert_eq!(document.sections[0].blocks, edited.sections[0].blocks[1..]);
        let removed = document.clone();
        undo.undo(&mut document).unwrap();
        assert_eq!(document, edited);
        undo.redo(&mut document).unwrap();
        assert_eq!(document, removed);
    }

    #[test]
    fn table_of_contents_manual_edits_validate_every_row_before_changing_headings() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            Block::TableOfContents(TableOfContents::new(vec![])),
            toc_test_heading(1, None, "First"),
            toc_test_heading(2, None, "Second"),
            toc_test_heading(4, None, "Level four"),
            Block::PageBreak,
            toc_test_heading(3, None, "   "),
        ];
        let original = document.clone();
        let entry = |level, text: &str, target_block_index| TableOfContentsEntryEdit {
            level,
            text: text.to_string(),
            target_block_index,
        };
        let edit = |title: &str, entries| DocumentCommand::UpdateTableOfContents {
            section_index: 0,
            block_index: 0,
            title: title.to_string(),
            entries,
        };
        let valid = entry(1, "Entry", 1);
        for invalid in [
            entry(4, "Entry", 2),
            entry(1, "", 2),
            entry(1, "Line\nbreak", 2),
            entry(1, "Invalid\u{ffff}", 2),
            entry(
                1,
                &"é".repeat(MAX_TABLE_OF_CONTENTS_ENTRY_TEXT_CHARS + 1),
                2,
            ),
            entry(1, "Duplicate target", 1),
            entry(1, "Target outside document", 99),
            entry(1, "Unsupported heading level", 3),
            entry(1, "Target is not a heading", 4),
            entry(1, "Target is a blank heading", 5),
        ] {
            assert!(document
                .apply_command(edit("New title", vec![valid.clone(), invalid]))
                .is_err());
            assert_eq!(document, original);
        }
        for invalid in [
            edit("  ", vec![]),
            edit(&"é".repeat(MAX_TABLE_OF_CONTENTS_TITLE_CHARS + 1), vec![]),
            edit("Too many", vec![valid; MAX_TABLE_OF_CONTENTS_ENTRIES + 1]),
            DocumentCommand::UpdateTableOfContents {
                section_index: 0,
                block_index: 1,
                title: "Not contents".to_string(),
                entries: vec![],
            },
            DocumentCommand::RemoveTableOfContents {
                section_index: 0,
                block_index: 1,
            },
            DocumentCommand::RemoveTableOfContents {
                section_index: 1,
                block_index: 0,
            },
        ] {
            assert!(document.apply_command(invalid).is_err());
            assert_eq!(document, original);
        }
        document.apply_command(edit("Title only", vec![])).unwrap();
        assert_eq!(
            document.sections[0].blocks[0],
            Block::TableOfContents(TableOfContents {
                title: "Title only".to_string(),
                entries: vec![]
            })
        );
    }

    #[test]
    fn table_of_contents_refresh_omits_pending_deletions_and_bounds_generated_labels() {
        let mut document = Document::new_untitled();
        let change = |text, kind| Inline {
            tracked_change: Some(TrackedChange {
                id: "chg-heading".to_string(),
                kind,
                author: "Editor".to_string(),
                created_at: Timestamp::UNIX_EPOCH,
            }),
            ..Inline::text(text)
        };
        document.sections[0].blocks = vec![
            Block::TableOfContents(TableOfContents {
                title: "Report index".to_string(),
                entries: vec![],
            }),
            Block::Heading(Heading {
                bookmark_id: Some("mixed".to_string()),
                level: 1,
                inlines: vec![
                    Inline::text("Heading\n"),
                    change("deleted ", TrackedChangeKind::Deletion),
                    change("inserted", TrackedChangeKind::Insertion),
                ],
            }),
            Block::Heading(Heading {
                bookmark_id: None,
                level: 2,
                inlines: vec![change("invisible", TrackedChangeKind::Deletion)],
            }),
            toc_test_heading(
                3,
                None,
                &"é".repeat(MAX_TABLE_OF_CONTENTS_ENTRY_TEXT_CHARS + 1),
            ),
        ];
        document.sections[0].blocks.extend(
            (0..MAX_TABLE_OF_CONTENTS_ENTRIES)
                .map(|index| toc_test_heading(2, None, &format!("Extra heading {index}"))),
        );
        document
            .apply_command(DocumentCommand::InsertOrUpdateTableOfContents {
                section_index: 0,
                block_index: 0,
            })
            .unwrap();
        let Block::TableOfContents(contents) = &document.sections[0].blocks[0] else {
            panic!("expected refreshed contents");
        };
        assert_eq!(contents.title, "Report index");
        assert_eq!(contents.entries.len(), MAX_TABLE_OF_CONTENTS_ENTRIES);
        assert_eq!(contents.entries[0].text, "Heading inserted");
        assert_eq!(contents.entries[0].target_bookmark_id, "mixed");
        assert_eq!(
            contents.entries[1].text,
            "é".repeat(MAX_TABLE_OF_CONTENTS_ENTRY_TEXT_CHARS)
        );
        assert!(!contents
            .entries
            .iter()
            .any(|entry| entry.text.contains("invisible")));
    }

    fn toc_test_heading(level: u8, bookmark_id: Option<&str>, text: &str) -> Block {
        Block::Heading(Heading {
            bookmark_id: bookmark_id.map(str::to_string),
            level,
            inlines: vec![Inline::text(text)],
        })
    }

    #[test]
    fn command_updates_title_and_undo_redo_restores_state() {
        let mut document = Document::new_untitled();
        let original_title = document.meta.title.clone();
        let mut undo = UndoStack::default();

        undo.apply(
            &mut document,
            DocumentCommand::UpdateTitle {
                title: "Draft".to_string(),
            },
        )
        .expect("title update should apply");
        assert_eq!(document.meta.title, "Draft");

        undo.undo(&mut document).expect("undo should restore title");
        assert_eq!(document.meta.title, original_title);

        undo.redo(&mut document).expect("redo should reapply title");
        assert_eq!(document.meta.title, "Draft");
    }

    #[test]
    fn command_batches_preserve_moved_annotations_and_one_step_history() {
        let mut document = Document::new_untitled();
        let mut marked = Inline::text("reviewed claim");
        marked.comment_ids.push("cmt-claim".to_string());
        let Block::Paragraph(original_paragraph) = &mut document.sections[0].blocks[0] else {
            panic!("initial paragraph expected");
        };
        original_paragraph.inlines = vec![Inline::text("Unmarked "), marked];
        document
            .apply_commands(vec![
                DocumentCommand::AddComment {
                    id: "cmt-claim".to_string(),
                    author: None,
                    body: "Check the wording".to_string(),
                },
                DocumentCommand::InsertNote {
                    section_index: 0,
                    block_index: 0,
                    inline_index: 2,
                    id: "note-source".to_string(),
                    kind: NoteKind::Footnote,
                    label: None,
                    body: "Source for the claim".to_string(),
                },
            ])
            .expect("annotations should be added");
        let original = document.clone();
        let joined = original.sections[0].blocks[0].clone();
        let Block::Paragraph(mut last) = joined.clone() else {
            panic!("annotated paragraph expected");
        };
        last.inlines.remove(0);

        let mut undo = UndoStack::default();
        assert!(undo
            .apply_commands(
                &mut document,
                vec![
                    DocumentCommand::ReplaceBlock {
                        section_index: 0,
                        block_index: 0,
                        block: body_paragraph("Unmarked "),
                    },
                    DocumentCommand::InsertBlock {
                        section_index: 0,
                        block_index: 1,
                        block: Block::Paragraph(last),
                    },
                ],
            )
            .expect("split should apply"));
        assert_eq!(document.sections[0].blocks.len(), 2);
        assert_eq!(document.comments, original.comments);
        assert_eq!(document.notes, original.notes);
        let split = document.clone();
        undo.undo(&mut document).expect("one undo should join");
        assert_eq!(document, original);
        assert_eq!(undo.undo(&mut document), Err(DocumentError::NothingToUndo));
        undo.redo(&mut document).expect("one redo should split");
        assert_eq!(document, split);

        assert!(undo
            .apply_commands(
                &mut document,
                vec![
                    DocumentCommand::DeleteBlock {
                        section_index: 0,
                        block_index: 1,
                    },
                    DocumentCommand::ReplaceBlock {
                        section_index: 0,
                        block_index: 0,
                        block: joined,
                    },
                ],
            )
            .expect("join should apply"));
        assert_eq!(document.sections[0].blocks, original.sections[0].blocks);
        assert_eq!(document.comments, original.comments);
        assert_eq!(document.notes, original.notes);
        undo.undo(&mut document).expect("one undo should split");
        assert_eq!(document, split);
        undo.redo(&mut document).expect("one redo should join");

        undo.apply_commands(
            &mut document,
            vec![DocumentCommand::ReplaceBlock {
                section_index: 0,
                block_index: 0,
                block: body_paragraph("Unmarked"),
            }],
        )
        .expect("removing the annotated text should apply");
        assert!(document.comments.is_empty());
        assert!(document.notes.is_empty());
    }

    #[test]
    fn failed_and_sanitized_noop_batches_preserve_state_and_redo() {
        let mut document = Document::new_untitled();
        let before = document.clone();
        let mut undo = UndoStack::default();
        undo.apply(
            &mut document,
            DocumentCommand::UpdateTitle {
                title: "Draft".to_string(),
            },
        )
        .expect("title should update");
        let after = document.clone();
        undo.undo(&mut document).expect("title should revert");

        let invalid_batch = vec![
            DocumentCommand::UpdateTitle {
                title: "Invalid batch".to_string(),
            },
            DocumentCommand::DeleteBlock {
                section_index: 0,
                block_index: 1,
            },
        ];
        let invalid_error = Err(DocumentError::BlockOutOfBounds { block_index: 1 });
        assert_eq!(
            document.apply_commands(invalid_batch.clone()),
            invalid_error
        );
        assert_eq!(
            undo.apply_commands(&mut document, invalid_batch),
            invalid_error
        );

        let mut block = document.sections[0].blocks[0].clone();
        let Block::Paragraph(paragraph) = &mut block else {
            panic!("initial paragraph expected");
        };
        let mut inline = Inline::text("");
        inline.text.push_str("\u{0C}\u{7F}\u{FFFF}");
        paragraph.inlines.push(inline);
        assert!(!undo
            .apply_commands(
                &mut document,
                vec![DocumentCommand::ReplaceBlock {
                    section_index: 0,
                    block_index: 0,
                    block,
                }],
            )
            .expect("stripped text should leave the document untouched"));
        assert_eq!(document, before);
        assert_eq!(undo.undo(&mut document), Err(DocumentError::NothingToUndo));
        undo.redo(&mut document)
            .expect("redo should remain available");
        assert_eq!(document, after);
    }

    #[test]
    fn command_updates_page_setup() {
        let mut document = Document::new_untitled();
        let page = PageSetup {
            width_mm: 148,
            height_mm: 210,
            margin_top_mm: 20,
            margin_right_mm: 18,
            margin_bottom_mm: 20,
            margin_left_mm: 18,
        };

        document
            .apply_command(DocumentCommand::UpdatePageSetup {
                section_index: 0,
                page: page.clone(),
            })
            .expect("page setup should update");

        assert_eq!(document.sections[0].page, page);
    }

    #[test]
    fn command_updates_page_region_and_first_page_toggle() {
        let mut document = Document::new_untitled();
        let blocks = vec![PageRegionBlock::Paragraph(PageRegionParagraph {
            inlines: vec![
                Inline::text("Draft page "),
                Inline::field(PageField::PageNumber),
            ],
        })];

        document
            .apply_command(DocumentCommand::UpdatePageRegion {
                section_index: 0,
                region: PageRegionKind::Header,
                blocks: blocks.clone(),
            })
            .expect("header should update");
        document
            .apply_command(DocumentCommand::SetDifferentFirstPage {
                section_index: 0,
                enabled: true,
            })
            .expect("first page toggle should update");

        assert_eq!(document.sections[0].page_regions.header.blocks, blocks);
        assert!(document.sections[0].page_regions.different_first_page);
    }

    #[test]
    fn region_selection_uses_physical_parity_and_respects_blank_overrides() {
        let region = |label| PageRegion {
            blocks: vec![PageRegionBlock::Paragraph(PageRegionParagraph {
                inlines: vec![Inline::text(label)],
            })],
            read_only: false,
        };
        let mut r = PageRegions {
            header: region("Odd header"),
            footer: region("Odd footer"),
            first_header: region("First header"),
            even_footer: region("Even footer"),
            different_first_page: true,
            different_even_pages: true,
            ..Default::default()
        };
        assert_eq!(
            r.for_page_in_section(1, true),
            (&r.first_header, &r.first_footer)
        );
        assert_eq!(
            r.for_page_in_section(2, false),
            (&r.even_header, &r.even_footer)
        );
        assert_eq!(r.for_page_in_section(3, false), (&r.header, &r.footer));
        assert_eq!(
            r.for_page_in_section(4, true),
            (&r.first_header, &r.first_footer)
        );
        r.different_first_page = false;
        assert_eq!(
            r.for_page_in_section(4, true),
            (&r.even_header, &r.even_footer)
        );
        r.different_even_pages = false;
        assert_eq!(r.for_page_in_section(4, false), (&r.header, &r.footer));
    }

    #[test]
    fn even_page_commands_are_atomic_and_compatible_with_older_documents() {
        let mut doc = Document::new_untitled();
        let mut undo = UndoStack::default();
        let legacy: PageRegions = serde_json::from_str(r#"{"different_first_page":true}"#).unwrap();
        assert_eq!(
            serde_json::to_string(&legacy).unwrap(),
            r#"{"different_first_page":true}"#
        );
        assert!(!legacy.different_even_pages);
        let toggle: DocumentCommand = serde_json::from_str(
            r#"{"type":"set_different_even_pages","section_index":0,"enabled":true}"#,
        )
        .unwrap();
        let mut commands = vec![toggle];
        for region in [PageRegionKind::EvenHeader, PageRegionKind::EvenFooter] {
            commands.push(DocumentCommand::UpdatePageRegion {
                section_index: 0,
                region,
                blocks: vec![PageRegionBlock::Paragraph(PageRegionParagraph {
                    inlines: vec![
                        Inline::text("Even\u{0001} "),
                        Inline::field(PageField::PageNumber),
                    ],
                })],
            });
        }
        let mut protected = doc.clone();
        protected.sections[0].page_regions.even_footer.read_only = true;
        assert!(protected.sections[0].page_regions.has_read_only_content());
        let before = protected.clone();
        assert_eq!(
            protected.apply_commands(commands.clone()),
            Err(DocumentError::ReadOnlyPageRegion {
                region: PageRegionKind::EvenFooter
            })
        );
        assert_eq!(protected, before);
        assert!(undo.apply_commands(&mut doc, commands).unwrap());
        let edited = doc.sections[0].page_regions.clone();
        assert!(edited.different_even_pages && edited.has_content());
        for region in [PageRegionKind::EvenHeader, PageRegionKind::EvenFooter] {
            let PageRegionBlock::Paragraph(p) = &edited.region(region).blocks[0];
            assert_eq!(p.inlines[0].text, "Even ");
            assert_eq!(p.inlines[1].field, Some(PageField::PageNumber));
        }
        undo.undo(&mut doc).unwrap();
        assert!(doc.sections[0].page_regions.is_default());
        undo.redo(&mut doc).unwrap();
        assert_eq!(doc.sections[0].page_regions, edited);
        doc.apply_command(DocumentCommand::SetDifferentEvenPages {
            section_index: 0,
            enabled: false,
        })
        .unwrap();
        let r = &doc.sections[0].page_regions;
        assert_eq!(r.even_footer, edited.even_footer);
        assert_eq!(r.for_page_in_section(2, false), (&r.header, &r.footer));
    }

    #[test]
    fn track_changes_recording_toggle_is_document_state() {
        let mut document = Document::new_untitled();

        document
            .apply_command(DocumentCommand::SetTrackChangesRecording { enabled: true })
            .expect("recording should enable");
        assert!(document.track_changes.recording);

        document
            .apply_command(DocumentCommand::SetTrackChangesRecording { enabled: false })
            .expect("recording should disable");
        assert!(!document.track_changes.recording);
    }

    #[test]
    fn tracked_change_accept_and_reject_individual_changes() {
        let created_at = "2026-06-25T12:00:00Z".parse::<Timestamp>().unwrap();
        let insertion = TrackedChange {
            id: "chg-insert".to_string(),
            kind: TrackedChangeKind::Insertion,
            author: DEFAULT_TRACKED_CHANGE_AUTHOR.to_string(),
            created_at,
        };
        let deletion = TrackedChange {
            id: "chg-delete".to_string(),
            kind: TrackedChangeKind::Deletion,
            author: DEFAULT_TRACKED_CHANGE_AUTHOR.to_string(),
            created_at,
        };
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![
                Inline::text("Keep "),
                Inline {
                    text: "added".to_string(),
                    marks: Vec::new(),
                    link: None,
                    comment_ids: Vec::new(),
                    style: Default::default(),
                    field: None,
                    note_reference: None,
                    tracked_change: Some(insertion.clone()),
                },
                Inline {
                    text: " removed".to_string(),
                    marks: Vec::new(),
                    link: None,
                    comment_ids: Vec::new(),
                    style: Default::default(),
                    field: None,
                    note_reference: None,
                    tracked_change: Some(deletion.clone()),
                },
            ],
        })];

        document
            .apply_command(DocumentCommand::AcceptTrackedChange {
                id: insertion.id.clone(),
            })
            .expect("insertion should accept");
        let Block::Paragraph(paragraph) = &document.sections[0].blocks[0] else {
            panic!("block should remain a paragraph");
        };
        assert_eq!(paragraph.inlines[1].text, "added");
        assert_eq!(paragraph.inlines[1].tracked_change, None);
        assert!(paragraph.inlines.iter().any(|inline| inline
            .tracked_change
            .as_ref()
            .map(|change| &change.id)
            == Some(&deletion.id)));

        document
            .apply_command(DocumentCommand::RejectTrackedChange {
                id: deletion.id.clone(),
            })
            .expect("deletion should reject");
        let Block::Paragraph(paragraph) = &document.sections[0].blocks[0] else {
            panic!("block should remain a paragraph");
        };
        assert_eq!(
            paragraph
                .inlines
                .iter()
                .map(|inline| inline.text.as_str())
                .collect::<String>(),
            "Keep added removed"
        );
        assert!(paragraph
            .inlines
            .iter()
            .all(|inline| inline.tracked_change.is_none()));
    }

    #[test]
    fn tracked_change_accept_all_and_reject_all_cleanup_text_and_comments() {
        let created_at = "2026-06-25T12:00:00Z".parse::<Timestamp>().unwrap();
        let mut reject_document = Document::new_untitled();
        reject_document.comments.insert(
            "cmt-insert".to_string(),
            CommentThread {
                id: "cmt-insert".to_string(),
                author: DEFAULT_COMMENT_AUTHOR.to_string(),
                body: "Inserted range".to_string(),
                created_at,
                updated_at: created_at,
                resolved: false,
            },
        );
        reject_document.sections[0].blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![
                Inline::text("Before "),
                Inline {
                    text: "inserted".to_string(),
                    marks: Vec::new(),
                    link: None,
                    comment_ids: vec!["cmt-insert".to_string()],
                    style: Default::default(),
                    field: None,
                    note_reference: None,
                    tracked_change: Some(TrackedChange {
                        id: "chg-insert-all".to_string(),
                        kind: TrackedChangeKind::Insertion,
                        author: DEFAULT_TRACKED_CHANGE_AUTHOR.to_string(),
                        created_at,
                    }),
                },
                Inline {
                    text: " deleted".to_string(),
                    marks: Vec::new(),
                    link: None,
                    comment_ids: Vec::new(),
                    style: Default::default(),
                    field: None,
                    note_reference: None,
                    tracked_change: Some(TrackedChange {
                        id: "chg-delete-all".to_string(),
                        kind: TrackedChangeKind::Deletion,
                        author: DEFAULT_TRACKED_CHANGE_AUTHOR.to_string(),
                        created_at,
                    }),
                },
            ],
        })];

        reject_document
            .apply_command(DocumentCommand::RejectAllTrackedChanges)
            .expect("reject all should resolve");
        let Block::Paragraph(paragraph) = &reject_document.sections[0].blocks[0] else {
            panic!("block should remain a paragraph");
        };
        assert_eq!(
            paragraph
                .inlines
                .iter()
                .map(|inline| inline.text.as_str())
                .collect::<String>(),
            "Before  deleted"
        );
        assert!(reject_document.comments.is_empty());

        let mut accept_document = reject_document.clone();
        accept_document.comments.clear();
        accept_document.sections[0].blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![
                Inline::text("Before "),
                Inline {
                    text: "inserted".to_string(),
                    marks: Vec::new(),
                    link: None,
                    comment_ids: Vec::new(),
                    style: Default::default(),
                    field: None,
                    note_reference: None,
                    tracked_change: Some(TrackedChange {
                        id: "chg-insert-all".to_string(),
                        kind: TrackedChangeKind::Insertion,
                        author: DEFAULT_TRACKED_CHANGE_AUTHOR.to_string(),
                        created_at,
                    }),
                },
                Inline {
                    text: " deleted".to_string(),
                    marks: Vec::new(),
                    link: None,
                    comment_ids: Vec::new(),
                    style: Default::default(),
                    field: None,
                    note_reference: None,
                    tracked_change: Some(TrackedChange {
                        id: "chg-delete-all".to_string(),
                        kind: TrackedChangeKind::Deletion,
                        author: DEFAULT_TRACKED_CHANGE_AUTHOR.to_string(),
                        created_at,
                    }),
                },
            ],
        })];

        accept_document
            .apply_command(DocumentCommand::AcceptAllTrackedChanges)
            .expect("accept all should resolve");
        let Block::Paragraph(paragraph) = &accept_document.sections[0].blocks[0] else {
            panic!("block should remain a paragraph");
        };
        assert_eq!(
            paragraph
                .inlines
                .iter()
                .map(|inline| inline.text.as_str())
                .collect::<String>(),
            "Before inserted"
        );
        assert!(paragraph
            .inlines
            .iter()
            .all(|inline| inline.tracked_change.is_none()));
    }

    #[test]
    fn read_only_page_region_rejects_command_update() {
        let mut document = Document::new_untitled();
        document.sections[0].page_regions.footer.read_only = true;

        let err = document
            .apply_command(DocumentCommand::UpdatePageRegion {
                section_index: 0,
                region: PageRegionKind::Footer,
                blocks: vec![PageRegionBlock::Paragraph(PageRegionParagraph {
                    inlines: vec![Inline::text("Replacement")],
                })],
            })
            .expect_err("read-only region should reject updates");

        assert_eq!(
            err,
            DocumentError::ReadOnlyPageRegion {
                region: PageRegionKind::Footer
            }
        );
    }

    #[test]
    fn new_document_defaults_to_a4_page_setup() {
        let document = Document::new_untitled();

        assert_eq!(document.sections[0].page.width_mm, 210);
        assert_eq!(document.sections[0].page.height_mm, 297);
    }

    #[test]
    fn page_setup_rejects_invalid_dimensions_and_margins() {
        let mut document = Document::new_untitled();

        let dimension_error = document
            .apply_command(DocumentCommand::UpdatePageSetup {
                section_index: 0,
                page: PageSetup {
                    width_mm: 10,
                    ..PageSetup::default()
                },
            })
            .expect_err("tiny page width should fail");
        assert_eq!(
            dimension_error,
            DocumentError::InvalidPageSetup {
                reason: "page dimensions must be between 50mm and 500mm"
            }
        );

        let margin_error = document
            .apply_command(DocumentCommand::UpdatePageSetup {
                section_index: 0,
                page: PageSetup {
                    width_mm: 100,
                    margin_left_mm: 60,
                    margin_right_mm: 40,
                    ..PageSetup::default()
                },
            })
            .expect_err("margins that consume width should fail");
        assert_eq!(
            margin_error,
            DocumentError::InvalidPageSetup {
                reason: "horizontal margins must fit within page width"
            }
        );
    }

    #[test]
    fn empty_title_is_rejected() {
        let mut document = Document::new_untitled();

        let err = document
            .apply_command(DocumentCommand::UpdateTitle {
                title: " ".to_string(),
            })
            .expect_err("blank title should fail");

        assert_eq!(err, DocumentError::EmptyField { field: "title" });
    }

    #[test]
    fn image_caption_and_alt_contribute_to_document_text_stats() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![Block::Image(ImageBlock {
            asset_id: "image-1.png".to_string(),
            presentation: ImagePresentation {
                alignment: ImageAlignment::Center,
                scale_percent: 80,
                caption: Some("Visible caption".to_string()),
            },
            alt_text: Some("Chart alt".to_string()),
        })];

        let stats = document.stats();

        assert_eq!(stats.word_count, 4);
        assert_eq!(stats.character_count, "Chart altVisible caption".len());
    }

    #[test]
    fn stats_count_unspaced_script_characters_as_words() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![
            body_paragraph("你好"),
            body_paragraph("こんにちは"),
            body_paragraph("안녕"),
        ];

        let stats = document.stats();

        assert_eq!(stats.word_count, 2 + 5 + 2);
        assert_eq!(stats.character_count, 9);
    }

    #[test]
    fn stats_count_mixed_script_runs_per_word_and_per_character() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks =
            vec![body_paragraph("hello 你好"), body_paragraph("abc你好def")];

        let stats = document.stats();

        assert_eq!(stats.word_count, 3 + 4);
    }

    #[test]
    fn stats_count_canonically_equivalent_hangul_the_same() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![body_paragraph("abc안녕 def\u{85}words")];
        let composed = document.stats();
        document.sections[0].blocks = vec![body_paragraph("abc안녕 def\u{85}words")];
        let decomposed = document.stats();

        assert_eq!(composed.word_count, 5);
        assert_eq!(decomposed.word_count, composed.word_count);
        assert_eq!(decomposed.character_count, composed.character_count + 4);
    }

    #[test]
    fn stats_count_thai_base_characters_and_skip_combining_marks() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![body_paragraph("สวัสดีครับ")];

        let stats = document.stats();

        assert_eq!(stats.word_count, 7);
        assert_eq!(stats.character_count, 10);
    }

    #[test]
    fn inline_text_strips_characters_forbidden_in_xml() {
        assert_eq!(
            Inline::text("paste\u{0C}and\u{7F}\u{FFFE}\u{FFFF}").text,
            "pasteand"
        );
        assert_eq!(
            Inline::text("tab\tnewline\nreturn\r").text,
            "tab\tnewline\nreturn\r"
        );
    }

    #[test]
    fn block_commands_strip_characters_forbidden_in_xml() {
        let mut document = Document::new_untitled();
        let inline = |text: &str| Inline {
            text: text.to_string(),
            marks: Vec::new(),
            link: None,
            comment_ids: Vec::new(),
            style: InlineStyle::default(),
            field: None,
            note_reference: None,
            tracked_change: None,
        };

        document
            .apply_command(DocumentCommand::ReplaceBlock {
                section_index: 0,
                block_index: 0,
                block: Block::Table(Table {
                    column_widths: Vec::new(),
                    rows: vec![TableRow {
                        cells: vec![TableCell {
                            presentation: Default::default(),
                            blocks: vec![Block::Paragraph(Paragraph {
                                bookmark_id: None,
                                style: StyleId::from("body"),
                                format: Default::default(),
                                inlines: vec![inline("cell\u{0C}text\u{7F}")],
                            })],
                        }],
                    }],
                }),
            })
            .expect("table should replace");

        document
            .apply_command(DocumentCommand::InsertBlock {
                section_index: 0,
                block_index: 0,
                block: Block::Image(ImageBlock {
                    asset_id: "image-1.png".to_string(),
                    presentation: ImagePresentation {
                        caption: Some("caption\u{0C}".to_string()),
                        ..Default::default()
                    },
                    alt_text: Some("alt\u{7F}".to_string()),
                }),
            })
            .expect("image should insert");

        let Block::Table(table) = &document.sections[0].blocks[1] else {
            panic!("table block should be preserved");
        };
        let Block::Paragraph(paragraph) = &table.rows[0].cells[0].blocks[0] else {
            panic!("cell block should be a paragraph");
        };
        assert_eq!(paragraph.inlines[0].text, "celltext");
        let Block::Image(image) = &document.sections[0].blocks[0] else {
            panic!("image block should be first");
        };
        assert_eq!(image.alt_text.as_deref(), Some("alt"));
        assert_eq!(image.presentation.caption.as_deref(), Some("caption"));
    }

    #[test]
    fn note_comment_and_title_commands_strip_characters_forbidden_in_xml() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![Inline {
                text: "Claim".to_string(),
                marks: Vec::new(),
                link: None,
                comment_ids: vec!["cmt-claim".to_string()],
                style: Default::default(),
                field: None,
                note_reference: None,
                tracked_change: None,
            }],
        })];

        document
            .apply_command(DocumentCommand::UpdateTitle {
                title: "Report\u{0C}".to_string(),
            })
            .expect("title should update");
        document
            .apply_command(DocumentCommand::InsertNote {
                section_index: 0,
                block_index: 0,
                inline_index: 1,
                id: "note-source".to_string(),
                kind: NoteKind::Footnote,
                body: "Source\u{FFFF}".to_string(),
                label: Some("1\u{0C}".to_string()),
            })
            .expect("note should insert");
        document
            .apply_command(DocumentCommand::AddComment {
                id: "cmt-claim".to_string(),
                author: Some("Local\u{0C}User".to_string()),
                body: "Check\u{7F}wording".to_string(),
            })
            .expect("comment should add");

        assert_eq!(document.meta.title, "Report");
        assert_eq!(document.notes["note-source"].body, "Source");
        let Block::Paragraph(paragraph) = &document.sections[0].blocks[0] else {
            panic!("block should remain a paragraph");
        };
        assert_eq!(paragraph.inlines[1].text, "1");
        assert_eq!(document.comments["cmt-claim"].body, "Checkwording");
        assert_eq!(document.comments["cmt-claim"].author, "LocalUser");
    }

    #[test]
    fn default_style_registry_contains_authoring_styles() {
        let document = Document::new_untitled();

        assert_eq!(
            document
                .style(&StyleId::from("body"))
                .map(|style| style.name.as_str()),
            Some("Normal")
        );
        assert_eq!(
            document
                .style(&StyleId::from("heading-1"))
                .map(|style| style.kind),
            Some(StyleKind::Paragraph)
        );
        assert_eq!(
            document
                .style(&StyleId::from("heading-3"))
                .map(|style| style.name.as_str()),
            Some("Heading 3")
        );
        assert_eq!(
            document
                .style(&StyleId::from("strong"))
                .map(|style| style.kind),
            Some(StyleKind::Character)
        );
        assert_eq!(
            document
                .style(&StyleId::from("landscape"))
                .map(|style| style.kind),
            Some(StyleKind::Page)
        );
        assert!(document.lists.contains_key("900w-unordered"));
        assert!(document.lists.contains_key("900w-ordered"));
    }

    #[test]
    fn style_registry_rejects_empty_style_name() {
        let mut document = Document::new_untitled();

        let err = document
            .register_style(Style {
                id: StyleId::from("caption"),
                name: " ".to_string(),
                kind: StyleKind::Paragraph,
                parent: None,
                properties: StyleProperties::default(),
            })
            .expect_err("blank style name should fail");

        assert_eq!(
            err,
            DocumentError::EmptyField {
                field: "style name"
            }
        );
    }

    #[test]
    fn command_updates_style_properties() {
        let mut document = Document::new_untitled();

        document
            .apply_command(DocumentCommand::UpdateStyle {
                style: Style {
                    id: StyleId::from("quote"),
                    name: "Quote".to_string(),
                    kind: StyleKind::Paragraph,
                    parent: None,
                    properties: StyleProperties {
                        paragraph: Some(ParagraphFormat {
                            alignment: Some(ParagraphAlignment::Justify),
                            line_spacing_per_mille: Some(1500),
                            spacing_before_mm: Some(2),
                            spacing_after_mm: Some(4),
                            indent_start_mm: Some(8),
                            indent_end_mm: None,
                            first_line_indent_mm: Some(-3),
                        }),
                        inline: None,
                        page: None,
                    },
                },
            })
            .expect("style update should apply");

        assert_eq!(
            document
                .style(&StyleId::from("quote"))
                .and_then(|style| style.properties.paragraph.as_ref())
                .and_then(|format| format.alignment),
            Some(ParagraphAlignment::Justify)
        );
    }

    #[test]
    fn comment_command_defaults_author_and_validates_body_and_id() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![Inline {
                text: "Reviewed range".to_string(),
                marks: Vec::new(),
                link: None,
                comment_ids: vec!["cmt-1234".to_string()],
                style: Default::default(),
                field: None,
                note_reference: None,
                tracked_change: None,
            }],
        })];

        document
            .apply_command(DocumentCommand::AddComment {
                id: "cmt-1234".to_string(),
                author: None,
                body: "  Please verify this sentence.  ".to_string(),
            })
            .expect("valid comment should be added");

        let comment = document.comments.get("cmt-1234").expect("comment exists");
        assert_eq!(comment.author, DEFAULT_COMMENT_AUTHOR);
        assert_eq!(comment.body, "Please verify this sentence.");
        assert!(!comment.resolved);

        let duplicate = document
            .apply_command(DocumentCommand::AddComment {
                id: "cmt-1234".to_string(),
                author: None,
                body: "Another comment".to_string(),
            })
            .expect_err("duplicate comment id should fail");
        assert_eq!(
            duplicate,
            DocumentError::CommentAlreadyExists {
                id: "cmt-1234".to_string()
            }
        );

        let invalid_id = document
            .apply_command(DocumentCommand::AddComment {
                id: "../bad".to_string(),
                author: None,
                body: "Body".to_string(),
            })
            .expect_err("unsafe comment id should fail");
        assert_eq!(invalid_id, DocumentError::InvalidCommentId);

        let empty_body = document
            .apply_command(DocumentCommand::AddComment {
                id: "cmt-empty".to_string(),
                author: None,
                body: "   ".to_string(),
            })
            .expect_err("empty body should fail");
        assert_eq!(empty_body, DocumentError::EmptyCommentBody);

        let long_body = document
            .apply_command(DocumentCommand::AddComment {
                id: "cmt-long".to_string(),
                author: None,
                body: "x".repeat(MAX_COMMENT_BODY_CHARS + 1),
            })
            .expect_err("long body should fail");
        assert_eq!(
            long_body,
            DocumentError::CommentBodyTooLong {
                max: MAX_COMMENT_BODY_CHARS
            }
        );

        let unanchored = document
            .apply_command(DocumentCommand::AddComment {
                id: "cmt-unanchored".to_string(),
                author: None,
                body: "Body".to_string(),
            })
            .expect_err("comment without selected text anchor should fail");
        assert_eq!(
            unanchored,
            DocumentError::CommentNotAnchored {
                id: "cmt-unanchored".to_string()
            }
        );
    }

    #[test]
    fn footnote_insert_command_updates_text_stats_and_undo_stack() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![Inline::text("Claim")],
        })];
        let mut undo = UndoStack::default();

        undo.apply(
            &mut document,
            DocumentCommand::InsertNote {
                section_index: 0,
                block_index: 0,
                inline_index: 1,
                id: "note-source".to_string(),
                kind: NoteKind::Footnote,
                body: "Source detail".to_string(),
                label: None,
            },
        )
        .expect("footnote should insert");

        let note = document.notes.get("note-source").expect("note exists");
        assert_eq!(note.kind, NoteKind::Footnote);
        assert_eq!(note.body, "Source detail");
        let Block::Paragraph(paragraph) = &document.sections[0].blocks[0] else {
            panic!("block should remain a paragraph");
        };
        assert_eq!(
            paragraph.inlines[1].note_reference,
            Some(InlineNoteReference {
                id: "note-source".to_string(),
                kind: NoteKind::Footnote,
                label: "1".to_string(),
            })
        );
        assert_eq!(document.stats().word_count, 3);

        undo.undo(&mut document)
            .expect("undo should remove footnote");
        assert!(document.notes.is_empty());
        undo.redo(&mut document)
            .expect("redo should restore footnote");
        assert!(document.notes.contains_key("note-source"));

        document
            .apply_command(DocumentCommand::InsertNote {
                section_index: 0,
                block_index: 0,
                inline_index: 2,
                id: "note-second".to_string(),
                kind: NoteKind::Footnote,
                body: "Second detail".to_string(),
                label: None,
            })
            .expect("second footnote should insert");
        document
            .apply_command(DocumentCommand::DeleteNote {
                id: "note-source".to_string(),
            })
            .expect("first footnote should delete");
        document
            .apply_command(DocumentCommand::InsertNote {
                section_index: 0,
                block_index: 0,
                inline_index: 2,
                id: "note-third".to_string(),
                kind: NoteKind::Footnote,
                body: "Third detail".to_string(),
                label: None,
            })
            .expect("third footnote should insert");
        let Block::Paragraph(paragraph) = &document.sections[0].blocks[0] else {
            panic!("block should remain a paragraph");
        };
        let labels = paragraph
            .inlines
            .iter()
            .filter_map(|inline| {
                inline
                    .note_reference
                    .as_ref()
                    .map(|reference| reference.label.as_str())
            })
            .collect::<Vec<_>>();
        assert_eq!(labels, vec!["2", "3"]);
    }

    #[test]
    fn footnote_add_update_delete_validate_and_prune_references() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![
                Inline::text("Body"),
                Inline::note_reference(InlineNoteReference {
                    id: "note-mismatch".to_string(),
                    kind: NoteKind::Footnote,
                    label: "1".to_string(),
                }),
                Inline::note_reference(InlineNoteReference {
                    id: "note-existing".to_string(),
                    kind: NoteKind::Endnote,
                    label: "i".to_string(),
                }),
            ],
        })];

        document
            .apply_command(DocumentCommand::AddNote {
                id: "note-existing".to_string(),
                kind: NoteKind::Endnote,
                body: "End matter".to_string(),
            })
            .expect("referenced endnote should add");

        let mismatched = document
            .apply_command(DocumentCommand::AddNote {
                id: "note-mismatch".to_string(),
                kind: NoteKind::Endnote,
                body: "Wrong kind".to_string(),
            })
            .expect_err("mismatched note kind should fail");
        assert_eq!(
            mismatched,
            DocumentError::NoteNotReferenced {
                id: "note-mismatch".to_string()
            }
        );

        document
            .apply_command(DocumentCommand::UpdateNote {
                id: "note-existing".to_string(),
                body: "Updated end matter".to_string(),
            })
            .expect("note should update");
        assert_eq!(document.notes["note-existing"].body, "Updated end matter");

        let unreferenced = document
            .apply_command(DocumentCommand::AddNote {
                id: "note-missing".to_string(),
                kind: NoteKind::Footnote,
                body: "Missing reference".to_string(),
            })
            .expect_err("unreferenced note should fail");
        assert_eq!(
            unreferenced,
            DocumentError::NoteNotReferenced {
                id: "note-missing".to_string()
            }
        );

        document
            .apply_command(DocumentCommand::DeleteNote {
                id: "note-existing".to_string(),
            })
            .expect("note should delete");
        assert!(document.notes.is_empty());
        let Block::Paragraph(paragraph) = &document.sections[0].blocks[0] else {
            panic!("block should remain a paragraph");
        };
        assert_eq!(paragraph.inlines.len(), 2);
        assert!(paragraph.inlines.iter().all(|inline| inline
            .note_reference
            .as_ref()
            .is_none_or(|reference| reference.id != "note-existing")));
    }

    #[test]
    fn comment_resolve_unresolve_and_delete_clean_anchors() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![Inline {
                text: "Reviewed range".to_string(),
                marks: Vec::new(),
                link: None,
                comment_ids: vec!["cmt-review".to_string()],
                style: Default::default(),
                field: None,
                note_reference: None,
                tracked_change: None,
            }],
        })];

        document
            .apply_command(DocumentCommand::AddComment {
                id: "cmt-review".to_string(),
                author: Some("Local User".to_string()),
                body: "Check wording".to_string(),
            })
            .expect("comment should add");
        document
            .apply_command(DocumentCommand::SetCommentResolved {
                id: "cmt-review".to_string(),
                resolved: true,
            })
            .expect("comment should resolve");
        assert!(document.comments["cmt-review"].resolved);
        document
            .apply_command(DocumentCommand::SetCommentResolved {
                id: "cmt-review".to_string(),
                resolved: false,
            })
            .expect("comment should unresolve");
        assert!(!document.comments["cmt-review"].resolved);

        document
            .apply_command(DocumentCommand::DeleteComment {
                id: "cmt-review".to_string(),
            })
            .expect("comment should delete");

        assert!(!document.comments.contains_key("cmt-review"));
        let Block::Paragraph(paragraph) = &document.sections[0].blocks[0] else {
            panic!("block should remain a paragraph");
        };
        assert!(paragraph.inlines[0].comment_ids.is_empty());
    }

    #[test]
    fn replacing_anchored_content_prunes_unanchored_comment_metadata() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![Inline {
                text: "Commented text".to_string(),
                marks: Vec::new(),
                link: None,
                comment_ids: vec!["cmt-delete-me".to_string()],
                style: Default::default(),
                field: None,
                note_reference: None,
                tracked_change: None,
            }],
        })];
        document
            .apply_command(DocumentCommand::AddComment {
                id: "cmt-delete-me".to_string(),
                author: None,
                body: "Remove with anchor".to_string(),
            })
            .expect("comment should add");

        document
            .apply_command(DocumentCommand::ReplaceBlock {
                section_index: 0,
                block_index: 0,
                block: Block::Paragraph(Paragraph {
                    bookmark_id: None,
                    style: StyleId::from("body"),
                    format: Default::default(),
                    inlines: vec![Inline::text("Plain replacement")],
                }),
            })
            .expect("block should replace");

        assert!(document.comments.is_empty());
    }

    fn body_paragraph(text: &str) -> Block {
        Block::Paragraph(Paragraph {
            bookmark_id: None,
            style: StyleId::from("body"),
            format: Default::default(),
            inlines: vec![Inline::text(text)],
        })
    }

    fn deeply_nested_list(depth: usize) -> Block {
        let mut current = body_paragraph("deep");
        for _ in 0..depth {
            current = Block::List(ListBlock {
                definition_id: "900w-unordered".to_string(),
                items: vec![ListItem {
                    level: 0,
                    blocks: vec![current],
                }],
            });
        }
        current
    }

    #[test]
    fn undo_ids_stop_before_wrapping() {
        let counter = AtomicU64::new(u64::MAX - 1);
        assert_eq!(reserve_undo_id(&counter), Some(u64::MAX - 1));
        assert_eq!(reserve_undo_id(&counter), None);
        assert_eq!(counter.load(Ordering::Relaxed), u64::MAX);
    }

    #[test]
    fn undo_history_is_capped_and_remains_usable() {
        let mut document = Document::new_untitled();
        let mut undo = UndoStack::default();
        let mut oldest_id = None;
        for index in 0..(MAX_UNDO_ENTRIES + 25) {
            let block_index = document.sections[0].blocks.len();
            undo.apply(
                &mut document,
                DocumentCommand::InsertBlock {
                    section_index: 0,
                    block_index,
                    block: body_paragraph(&format!("word-{index}")),
                },
            )
            .expect("insert should apply");
            if index == 0 {
                oldest_id = undo.history_entries().next().map(|entry| entry.id);
            }
        }
        assert_eq!(undo.past.len(), MAX_UNDO_ENTRIES);

        let snapshot = document.clone();
        assert!(!undo.restore_history(&mut document, oldest_id.unwrap()));
        assert_eq!(document, snapshot);

        let newest_id = undo.history_entries().next().unwrap().id;
        undo.undo(&mut document).expect("undo within window");
        assert!(!undo.restore_history(&mut document, newest_id));
        undo.redo(&mut document).expect("redo within window");
        assert_ne!(undo.history_entries().next().unwrap().id, newest_id);
        assert!(!undo.restore_history(&mut document, newest_id));
        assert_eq!(document, snapshot);
    }

    #[test]
    fn restoring_a_snapshot_is_one_edit_and_discards_the_old_redo_branch() {
        let mut document = Document::new_untitled();
        document.meta.modified_at = Timestamp::UNIX_EPOCH;
        document.sections[0].blocks = vec![body_paragraph("Historical version")];
        let original = document.clone();
        let mut undo = UndoStack::default();
        for title in ["Second version", "Third version"] {
            undo.apply(
                &mut document,
                DocumentCommand::UpdateTitle {
                    title: title.into(),
                },
            )
            .unwrap();
        }

        undo.undo(&mut document).unwrap();
        let before_restore = document.clone();
        let original_id = undo.history_entries().next().unwrap().id;
        assert!(undo.restore_history(&mut document, original_id));
        let restored = document.clone();
        assert!(restored.meta.modified_at > original.meta.modified_at);
        document.meta.modified_at = original.meta.modified_at;
        assert_eq!(document, original);
        document = restored.clone();

        assert_eq!(undo.redo(&mut document), Err(DocumentError::NothingToRedo));
        undo.undo(&mut document).unwrap();
        assert_eq!(document, before_restore);
        undo.redo(&mut document).unwrap();
        assert_eq!(document, restored);
    }

    #[test]
    fn deeply_nested_document_does_not_overflow_text_walkers() {
        let mut document = Document::new_untitled();
        document.sections[0].blocks = vec![deeply_nested_list(50_000)];

        let handle = std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(move || {
                let _ = document.stats();
                std::mem::forget(document);
            })
            .expect("stats thread should spawn");
        handle
            .join()
            .expect("stats must not overflow the stack on deeply nested documents");
    }
}
